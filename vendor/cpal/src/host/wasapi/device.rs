use std::{
    cell::RefCell,
    ffi::OsString,
    fmt,
    hash::Hash,
    mem,
    os::windows::ffi::OsStringExt,
    ptr,
    rc::Rc,
    slice,
    sync::{Arc, Mutex},
    time::Duration,
};

use crate::{
    error::ResultExt,
    host::{com::ComString, ErrorCallbackArc},
    BufferSize, Data, DeviceDescription, DeviceDescriptionBuilder, DeviceDirection, DeviceId,
    DeviceType, Error, ErrorKind, FrameCount, InputCallbackInfo, InterfaceType, OutputCallbackInfo,
    SampleFormat, SampleRate, StreamConfig, SupportedBufferSize, SupportedStreamConfig,
    SupportedStreamConfigRange, COMMON_SAMPLE_RATES,
};

use windows::{
    core::{Interface, GUID},
    Win32::{
        Devices::Properties,
        Foundation::{self, PROPERTYKEY},
        Media::{Audio, Audio::IAudioRenderClient, KernelStreaming, Multimedia},
        System::{
            Com,
            Com::{StructuredStorage, STGM_READ},
            Variant::{VT_LPWSTR, VT_UI4},
        },
        UI::Shell::PropertiesSystem::IPropertyStore,
    },
};

use super::stream::{AudioClientFlow, DefaultDeviceMonitor, OwnedEvent, Stream, StreamInner};
pub use crate::iter::{SupportedInputConfigs, SupportedOutputConfigs};
use crate::{host::com, traits::DeviceTrait};

// PKEY_AudioEndpoint properties not yet in windows-rs

/// PKEY_AudioEndpoint_FormFactor (PID 0) - VT_UI4 containing EndpointFormFactor enum
const PKEY_AUDIOENDPOINT_FORMFACTOR: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e),
    pid: 0,
};

/// PKEY_AudioEndpoint_JackSubType (PID 8) - VT_LPWSTR containing KS node type GUID
const PKEY_AUDIOENDPOINT_JACKSUBTYPE: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e),
    pid: 8,
};

const DEFAULT_FLAGS: u32 = Audio::AUDCLNT_STREAMFLAGS_EVENTCALLBACK;

/// Cached audio client belonging to this device's calling thread.
#[derive(Clone)]
struct IAudioClientWrapper(Audio::IAudioClient);

/// Owned target description transferred to the stream worker so no COM object crosses threads.
pub(super) enum StreamTarget {
    DefaultOutput,
    DefaultInput,
    Specific(Vec<u16>),
}

/// Distinguishes how a `Device` was obtained so streams know which activation path to use.
#[derive(Clone, Debug)]
enum DeviceHandle {
    DefaultOutput,
    DefaultInput,
    Specific(Audio::IMMDevice),
}

/// An opaque type that identifies an end point.
#[derive(Clone)]
pub struct Device {
    device: DeviceHandle,
    /// We cache an uninitialized `IAudioClient` for concrete `Specific` devices so that we can
    /// query formats without repeatedly activating/destroying clients. `Rc<RefCell<_>>` keeps
    /// `Device` strictly `!Send` and `!Sync` (apartment-bound).
    future_audio_client: Rc<RefCell<Option<IAudioClientWrapper>>>,
}

impl DeviceTrait for Device {
    type SupportedInputConfigs = SupportedInputConfigs;
    type SupportedOutputConfigs = SupportedOutputConfigs;
    type Stream = Stream;

    fn description(&self) -> Result<DeviceDescription, Error> {
        Device::description(self)
    }

    fn id(&self) -> Result<DeviceId, Error> {
        Self::id(self)
    }

    fn supports_input(&self) -> bool {
        self.data_flow() == Audio::eCapture
    }

    fn supports_output(&self) -> bool {
        self.data_flow() == Audio::eRender
    }

    fn supported_input_configs(&self) -> Result<Self::SupportedInputConfigs, Error> {
        Self::supported_input_configs(self)
    }

    fn supported_output_configs(&self) -> Result<Self::SupportedOutputConfigs, Error> {
        Self::supported_output_configs(self)
    }

    fn default_input_config(&self) -> Result<SupportedStreamConfig, Error> {
        Self::default_input_config(self)
    }

    fn default_output_config(&self) -> Result<SupportedStreamConfig, Error> {
        Self::default_output_config(self)
    }

    fn build_input_stream_raw<D, E>(
        &self,
        config: StreamConfig,
        sample_format: SampleFormat,
        data_callback: D,
        error_callback: E,
        _timeout: Option<Duration>,
    ) -> Result<Self::Stream, Error>
    where
        D: FnMut(&Data, &InputCallbackInfo) + Send + 'static,
        E: FnMut(Error) + Send + 'static,
    {
        crate::validate_stream_config(&config)?;
        let target = self.stream_target()?;
        let error_callback: ErrorCallbackArc = Arc::new(Mutex::new(error_callback));
        Stream::new_input(target, config, sample_format, data_callback, error_callback)
    }

    fn build_output_stream_raw<D, E>(
        &self,
        config: StreamConfig,
        sample_format: SampleFormat,
        data_callback: D,
        error_callback: E,
        _timeout: Option<Duration>,
    ) -> Result<Self::Stream, Error>
    where
        D: FnMut(&mut Data, &OutputCallbackInfo) + Send + 'static,
        E: FnMut(Error) + Send + 'static,
    {
        crate::validate_stream_config(&config)?;
        let target = self.stream_target()?;
        // Keep `playback` monotonic: an underrun can saturate `buffered` to zero, pulling
        // `playback` backward.
        let data_callback = crate::host::monotonic_output_callback(data_callback);
        let error_callback: ErrorCallbackArc = Arc::new(Mutex::new(error_callback));
        Stream::new_output(target, config, sample_format, data_callback, error_callback)
    }
}

struct Endpoint {
    endpoint: Audio::IMMEndpoint,
}

// Use RAII to make sure CoTaskMemFree is called when we are responsible for freeing.
struct WaveFormatExPtr(*mut Audio::WAVEFORMATEX);

impl Drop for WaveFormatExPtr {
    fn drop(&mut self) {
        unsafe {
            Com::CoTaskMemFree(Some(self.0 as *mut _));
        }
    }
}

unsafe fn immendpoint_from_immdevice(device: Audio::IMMDevice) -> Audio::IMMEndpoint {
    device
        .cast::<Audio::IMMEndpoint>()
        .expect("could not query IMMDevice interface for IMMEndpoint")
}

unsafe fn data_flow_from_immendpoint(endpoint: &Audio::IMMEndpoint) -> Audio::EDataFlow {
    endpoint
        .GetDataFlow()
        .expect("could not get endpoint data_flow")
}

// Given the audio client and format, returns whether the audio engine supports it natively in
// shared mode without format conversion.
pub unsafe fn is_format_supported(
    client: &Audio::IAudioClient,
    waveformatex_ptr: *const Audio::WAVEFORMATEX,
) -> Result<bool, Error> {
    let mut closest_match: *mut Audio::WAVEFORMATEX = ptr::null_mut();
    let hr = client.IsFormatSupported(
        Audio::AUDCLNT_SHAREMODE_SHARED,
        waveformatex_ptr,
        Some(&mut closest_match),
    );
    if !closest_match.is_null() {
        let _free = WaveFormatExPtr(closest_match);
    }

    match hr {
        Audio::AUDCLNT_E_DEVICE_INVALIDATED | Audio::AUDCLNT_E_SERVICE_NOT_RUNNING => {
            Err(Error::from(windows::core::Error::from_hresult(hr)))
        }
        // S_OK: format is natively supported, Initialize will accept it without conversion.
        // S_FALSE: only usable when AUTOCONVERTPCM is set (output).
        _ => Ok(hr == Foundation::S_OK),
    }
}

// Get a cpal Format from a WAVEFORMATEX.
unsafe fn format_from_waveformatex_ptr(
    waveformatex_ptr: *const Audio::WAVEFORMATEX,
    audio_client: &Audio::IAudioClient,
) -> Option<SupportedStreamConfig> {
    fn cmp_guid(a: &GUID, b: &GUID) -> bool {
        (a.data1, a.data2, a.data3, a.data4) == (b.data1, b.data2, b.data3, b.data4)
    }
    let sample_format = match (
        (*waveformatex_ptr).wBitsPerSample,
        (*waveformatex_ptr).wFormatTag as u32,
    ) {
        (8, Audio::WAVE_FORMAT_PCM) => SampleFormat::U8,
        (16, Audio::WAVE_FORMAT_PCM) => SampleFormat::I16,
        (32, Multimedia::WAVE_FORMAT_IEEE_FLOAT) => SampleFormat::F32,
        (64, Multimedia::WAVE_FORMAT_IEEE_FLOAT) => SampleFormat::F64,
        (n_bits, KernelStreaming::WAVE_FORMAT_EXTENSIBLE) => {
            let waveformatextensible_ptr = waveformatex_ptr as *const Audio::WAVEFORMATEXTENSIBLE;
            let sub = unsafe { (*waveformatextensible_ptr).SubFormat };
            let valid_bits = unsafe { (*waveformatextensible_ptr).Samples.wValidBitsPerSample };

            if cmp_guid(&sub, &KernelStreaming::KSDATAFORMAT_SUBTYPE_PCM) {
                match n_bits {
                    8 => SampleFormat::U8,
                    16 => SampleFormat::I16,
                    24 => SampleFormat::I24,
                    32 if valid_bits == 24 => SampleFormat::I24,
                    32 => SampleFormat::I32,
                    64 => SampleFormat::I64,
                    _ => return None,
                }
            } else if cmp_guid(&sub, &Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT) {
                match n_bits {
                    32 => SampleFormat::F32,
                    64 => SampleFormat::F64,
                    _ => return None,
                }
            } else {
                return None;
            }
        }
        // Unknown data format returned by GetMixFormat.
        _ => return None,
    };

    let sample_rate = (*waveformatex_ptr).nSamplesPerSec;

    // GetBufferSizeLimits is only used for Hardware-Offloaded Audio
    // Processing, which was added in Windows 8, which places hardware
    // limits on the size of the audio buffer. If the sound system
    // *isn't* using offloaded audio, we're using a software audio
    // processing stack and have pretty much free rein to set buffer
    // size.
    //
    // In software audio stacks GetBufferSizeLimits returns
    // AUDCLNT_E_OFFLOAD_MODE_ONLY.
    //
    // https://docs.microsoft.com/en-us/windows-hardware/drivers/audio/hardware-offloaded-audio-processing
    let (mut min_buffer_duration, mut max_buffer_duration) = (0, 0);
    let buffer_size_is_limited = audio_client
        .cast::<Audio::IAudioClient2>()
        .and_then(|audio_client| {
            audio_client.GetBufferSizeLimits(
                waveformatex_ptr,
                true,
                &mut min_buffer_duration,
                &mut max_buffer_duration,
            )
        })
        .is_ok();
    let buffer_size = if buffer_size_is_limited {
        SupportedBufferSize::Range {
            min: buffer_duration_to_frames(min_buffer_duration, sample_rate),
            max: buffer_duration_to_frames(max_buffer_duration, sample_rate),
        }
    } else {
        // Software audio stack: no hardware buffer constraint to report.
        SupportedBufferSize::Unknown
    };

    let format = SupportedStreamConfig {
        channels: (*waveformatex_ptr).nChannels as _,
        sample_rate,
        buffer_size,
        sample_format,
    };
    Some(format)
}

// IMMDevice is apartment-bound. Do not send it (or its cached client) to another thread.

/// Maps PKEY_AudioEndpoint_JackSubType GUID to InterfaceType.
///
/// The JackSubType property contains a KS node type GUID string from Ksmedia.h
/// that specifies the physical connector type.
fn jacksubtype_to_interface_type(guid_str: &str) -> Option<InterfaceType> {
    let guid_upper = guid_str.to_uppercase();
    let typ = match guid_upper.as_str() {
        "{D9E55EA0-0C89-4692-84FF-EB3C4B0D172F}" => InterfaceType::Hdmi,
        "{E47E4031-3EA6-418D-8F9B-B73843CCB2AD}" => InterfaceType::DisplayPort,
        "{DFF21CE1-F70F-11D0-B917-00A0C9223196}" => InterfaceType::Spdif,
        _ => return None,
    };

    Some(typ)
}

/// Maps WASAPI FormFactor values to DeviceType and optionally InterfaceType.
fn form_factor_to_types(form_factor: u32) -> (DeviceType, Option<InterfaceType>) {
    match form_factor {
        0 => (DeviceType::Unknown, Some(InterfaceType::Network)), // RemoteNetworkDevice
        1 => (DeviceType::Speaker, None),                         // Speakers
        2 => (DeviceType::Unknown, Some(InterfaceType::Line)),    // LineLevel
        3 => (DeviceType::Headphones, None),                      // Headphones
        4 => (DeviceType::Microphone, None),                      // Microphone
        5 => (DeviceType::Headset, None),                         // Headset
        6 => (DeviceType::Handset, None),                         // Handset
        7 => (DeviceType::Unknown, None),                         // UnknownDigitalPassthrough
        8 => (DeviceType::Unknown, Some(InterfaceType::Spdif)),   // SPDIF
        9 => (DeviceType::Unknown, Some(InterfaceType::Hdmi)),    // DigitalAudioDisplayDevice
        _ => (DeviceType::Unknown, None), // UnknownFormFactor or future values
    }
}

/// Maps WASAPI EnumeratorName to InterfaceType.
fn enumerator_to_interface_type(enumerator: &str) -> Option<InterfaceType> {
    let typ = match enumerator.to_uppercase().as_str() {
        "HDAUDIO" => InterfaceType::BuiltIn,
        "USB" => InterfaceType::Usb,
        "BTHENUM" => InterfaceType::Bluetooth,
        "MMDEVAPI" | "SW" => InterfaceType::Virtual,
        _ => return None,
    };
    Some(typ)
}

impl Device {
    /// Copy the opaque endpoint ID; only this owned value crosses into a stream worker.
    fn owned_id(device: &Audio::IMMDevice) -> Result<Vec<u16>, windows::core::Error> {
        unsafe {
            let id = device.GetId()?;
            let guard = ComString(id);
            if guard.0.is_null() {
                return Err(windows::core::Error::from_hresult(Foundation::E_POINTER));
            }
            let mut owned = guard.0.as_wide().to_vec();
            owned.push(0);
            Ok(owned)
        }
    }

    fn stream_target(&self) -> Result<StreamTarget, Error> {
        match &self.device {
            DeviceHandle::DefaultOutput => Ok(StreamTarget::DefaultOutput),
            DeviceHandle::DefaultInput => Ok(StreamTarget::DefaultInput),
            DeviceHandle::Specific(device) => Self::owned_id(device)
                .map(StreamTarget::Specific)
                .map_err(Error::from),
        }
    }

    /// Resolve a stream target in the current thread's COM apartment.
    pub(super) fn from_stream_target(target: &StreamTarget) -> Result<Self, Error> {
        match target {
            StreamTarget::DefaultOutput => Ok(Self::default_output()),
            StreamTarget::DefaultInput => Ok(Self::default_input()),
            StreamTarget::Specific(id) => Self::from_id(id).map_err(Error::from),
        }
    }

    /// Resolve an owned endpoint ID in the current thread's COM apartment.
    pub(super) fn from_id(id: &[u16]) -> Result<Self, windows::core::Error> {
        debug_assert_eq!(id.last(), Some(&0));
        let enumerator = get_enumerator()?;
        let device = unsafe { enumerator.GetDevice(windows::core::PCWSTR(id.as_ptr()))? };
        Ok(Self::from_immdevice(device))
    }

    /// Resolve a virtual default once on this thread. Stream creation transfers
    /// only its endpoint ID to the worker, never the COM interface itself.
    pub(crate) fn snapshot_endpoint(&self) -> Result<Self, Error> {
        com::try_com_initialized().map_err(Error::from)?;
        self.resolve_immdevice().map(Self::from_immdevice)
    }

    fn resolve_immdevice(&self) -> Result<Audio::IMMDevice, Error> {
        match &self.device {
            DeviceHandle::DefaultOutput => resolve_default_endpoint(Audio::eRender),
            DeviceHandle::DefaultInput => resolve_default_endpoint(Audio::eCapture),
            DeviceHandle::Specific(device) => Ok(device.clone()),
        }
    }

    pub fn description(&self) -> Result<DeviceDescription, Error> {
        com::try_com_initialized().map_err(Error::from)?;
        let device = self.resolve_immdevice()?;
        unsafe {
            // Open the device's property store.
            let property_store = device
                .OpenPropertyStore(STGM_READ)
                .context("Failed to open device property store")?;

            // Query all available properties
            let friendly_name = get_property_string(
                &property_store,
                &Properties::DEVPKEY_Device_FriendlyName as *const _ as *const _,
            );

            let device_desc = get_property_string(
                &property_store,
                &Properties::DEVPKEY_Device_DeviceDesc as *const _ as *const _,
            );

            let interface_name = get_property_string(
                &property_store,
                &Properties::DEVPKEY_DeviceInterface_FriendlyName as *const _ as *const _,
            );

            let enumerator_name = get_property_string(
                &property_store,
                &Properties::DEVPKEY_Device_EnumeratorName as *const _ as *const _,
            );

            let form_factor = get_property_u32(
                &property_store,
                &PKEY_AUDIOENDPOINT_FORMFACTOR as *const _ as *const _,
            );

            let jack_subtype = get_property_string(
                &property_store,
                &PKEY_AUDIOENDPOINT_JACKSUBTYPE as *const _ as *const _,
            );

            // Prefer FriendlyName for name (e.g., "Speakers (XYZ Audio Adapter)"), fall back to DeviceDesc
            let name = friendly_name.or(device_desc).ok_or_else(|| {
                Error::with_message(
                    ErrorKind::DeviceNotAvailable,
                    "Failed to retrieve device name",
                )
            })?;

            // Get direction from data flow (eCapture = Input, eRender = Output)
            let direction = self.data_flow().into();

            // Determine device_type and initial interface_type from FormFactor
            let (device_type, mut interface_type) = form_factor
                .map(form_factor_to_types)
                .unwrap_or((DeviceType::Unknown, None));

            // Override interface_type from EnumeratorName if available
            if let Some(ref enumerator) = enumerator_name {
                if let Some(itype) = enumerator_to_interface_type(enumerator) {
                    interface_type = Some(itype);
                }
            }

            // JackSubType has highest priority for interface_type
            if let Some(ref jack_guid) = jack_subtype {
                if let Some(itype) = jacksubtype_to_interface_type(jack_guid) {
                    interface_type = Some(itype);
                }
            }

            let mut builder = DeviceDescriptionBuilder::new(name)
                .direction(direction)
                .device_type(device_type);

            if let Some(itype) = interface_type {
                builder = builder.interface_type(itype);
            }

            // Add interface name to driver field if available
            if let Some(iface_name) = interface_name {
                builder = builder.driver(iface_name);
            }

            Ok(builder.build())
        }
    }

    fn id(&self) -> Result<DeviceId, Error> {
        com::try_com_initialized().map_err(Error::from)?;
        let device = self.resolve_immdevice()?;
        unsafe {
            match device.GetId() {
                Ok(pwstr) => {
                    let guard = ComString(pwstr);
                    if guard.0.is_null() {
                        return Err(Error::with_message(
                            ErrorKind::BackendError,
                            "Device GetId returned null pointer",
                        ));
                    }
                    match guard.0.to_string() {
                        Ok(id_str) => Ok(DeviceId::new(crate::platform::HostId::Wasapi, id_str)),
                        Err(e) => Err(Error::with_message(
                            ErrorKind::BackendError,
                            format!("Failed to convert device ID to string: {e}"),
                        )),
                    }
                }
                Err(e) => Err(Error::from(e)),
            }
        }
    }

    fn from_immdevice(device: Audio::IMMDevice) -> Self {
        Device {
            device: DeviceHandle::Specific(device),
            future_audio_client: Rc::new(RefCell::new(None)),
        }
    }

    fn default_output() -> Self {
        Device {
            device: DeviceHandle::DefaultOutput,
            future_audio_client: Rc::new(RefCell::new(None)),
        }
    }

    fn default_input() -> Self {
        Device {
            device: DeviceHandle::DefaultInput,
            future_audio_client: Rc::new(RefCell::new(None)),
        }
    }

    /// Returns the underlying `IMMDevice`, resolving the current one for default devices.
    pub fn immdevice(&self) -> Option<Audio::IMMDevice> {
        self.resolve_immdevice().ok()
    }

    /// Creates a `DefaultDeviceMonitor` in the current thread's COM apartment for
    /// default-device streams, or `None` for specific devices.
    ///
    /// If `activated_default` is provided, re-checks the current default endpoint after
    /// registering the callback so a route switch during stream setup is never missed.
    pub(super) fn default_device_monitor(
        &self,
        activated_default: Option<&Audio::IMMDevice>,
    ) -> Result<Option<DefaultDeviceMonitor>, Error> {
        let flow = match &self.device {
            DeviceHandle::DefaultOutput => Audio::eRender,
            DeviceHandle::DefaultInput => Audio::eCapture,
            DeviceHandle::Specific(_) => return Ok(None),
        };
        let enumerator = get_enumerator().context("Failed to create device enumerator")?;
        let monitor = DefaultDeviceMonitor::new(enumerator, flow)?;
        if let Some(activated) = activated_default {
            let still_current = current_default_endpoint(flow)
                .is_some_and(|current| unsafe { endpoint_ids_match(&current, activated) });
            if !still_current {
                monitor.notify_default_changed();
            }
        }
        Ok(Some(monitor))
    }

    /// Synchronously activates `IAudioClient` on a concrete `IMMDevice` in the current thread's
    /// COM apartment. Avoids `ActivateAudioInterfaceAsync` (whose completion handler runs on an
    /// OS MTA thread and can require UI-thread consent for capture), so no COM object ever
    /// crosses apartments and activation never waits unboundedly on an async channel.
    fn activate_immdevice(device: &Audio::IMMDevice) -> Result<Audio::IAudioClient, Error> {
        unsafe { device.Activate(Com::CLSCTX_ALL, None).map_err(Error::from) }
    }

    /// Runs `f` with an uninitialized `IAudioClient` in the calling thread's COM apartment.
    ///
    /// Concrete `Specific` devices reuse their thread-local cached client; virtual default
    /// handles always resolve and activate the current system default endpoint so format
    /// queries never observe a stale pre-switch endpoint.
    fn with_audio_client<T>(
        &self,
        f: impl FnOnce(&Audio::IAudioClient) -> Result<T, Error>,
    ) -> Result<T, Error> {
        com::try_com_initialized().map_err(Error::from)?;
        match &self.device {
            DeviceHandle::DefaultOutput => {
                let device = resolve_default_endpoint(Audio::eRender)?;
                let client = Self::activate_immdevice(&device)?;
                f(&client)
            }
            DeviceHandle::DefaultInput => {
                let device = resolve_default_endpoint(Audio::eCapture)?;
                let client = Self::activate_immdevice(&device)?;
                f(&client)
            }
            DeviceHandle::Specific(device) => {
                let mut slot = self.future_audio_client.try_borrow_mut().map_err(|_| {
                    Error::with_message(ErrorKind::StreamInvalidated, "Audio client cache busy")
                })?;
                if slot.is_none() {
                    *slot = Some(IAudioClientWrapper(Self::activate_immdevice(device)?));
                }
                f(&slot.as_ref().unwrap().0)
            }
        }
    }

    /// Activates an uninitialized `IAudioClient` for a stream in the current (worker) thread's
    /// COM apartment, also returning the resolved concrete `IMMDevice` for default targets so
    /// the caller can detect route changes across `DefaultDeviceMonitor` registration.
    fn activate_stream_client(
        &self,
    ) -> Result<(Audio::IAudioClient, Option<Audio::IMMDevice>), Error> {
        com::try_com_initialized().map_err(Error::from)?;
        match &self.device {
            DeviceHandle::DefaultOutput => {
                let device = resolve_default_endpoint(Audio::eRender)?;
                let client = Self::activate_immdevice(&device)?;
                Ok((client, Some(device)))
            }
            DeviceHandle::DefaultInput => {
                let device = resolve_default_endpoint(Audio::eCapture)?;
                let client = Self::activate_immdevice(&device)?;
                Ok((client, Some(device)))
            }
            DeviceHandle::Specific(device) => {
                let mut slot = self.future_audio_client.try_borrow_mut().map_err(|_| {
                    Error::with_message(ErrorKind::StreamInvalidated, "Audio client cache busy")
                })?;
                let client = match slot.take() {
                    Some(cached) => cached.0,
                    None => Self::activate_immdevice(device)?,
                };
                Ok((client, None))
            }
        }
    }

    // There is no way to query the list of all formats that are supported by the
    // audio processor, so instead we just trial some commonly supported formats.
    //
    // Common formats are trialed by first getting the default format (returned via
    // `GetMixFormat`) and then mutating that format with common sample rates and
    // querying them via `IsFormatSupported`.
    //
    // When calling `IsFormatSupported` with the shared-mode audio engine, only the default
    // number of channels seems to be supported. Any, more or less returns an invalid
    // parameter error. Thus, we just assume that the default number of channels is the only
    // number supported.
    fn supported_formats(&self) -> Result<SupportedInputConfigs, Error> {
        // initializing COM because we call `CoTaskMemFree` to release the format.
        com::try_com_initialized().map_err(Error::from)?;

        self.with_audio_client(|client| unsafe {
            // Retrieve the pointer to the default WAVEFORMATEX.
            let default_waveformatex_ptr = client
                .GetMixFormat()
                .map(WaveFormatExPtr)
                .context("Failed to get mix format")?;

            // If the default format can't succeed we have no hope of finding other formats.
            if !is_format_supported(client, default_waveformatex_ptr.0)? {
                return Err(Error::with_message(
                    ErrorKind::UnsupportedConfig,
                    "Could not determine support for default audio format",
                ));
            }

            let format = match format_from_waveformatex_ptr(default_waveformatex_ptr.0, client) {
                Some(fmt) => fmt,
                None => {
                    return Err(Error::with_message(
                        ErrorKind::UnsupportedConfig,
                        "Default audio format could not be mapped to a supported configuration",
                    ));
                }
            };

            // Output streams use AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM so Initialize accepts any
            // format regardless of what IsFormatSupported returns. Capture streams do not;
            // only native formats will work.
            let is_output = self.data_flow() == Audio::eRender;

            // For output, restrict to rates the MF Resampler can handle; for capture, probe all.
            let mut sample_rates: Vec<SampleRate> = COMMON_SAMPLE_RATES
                .iter()
                .copied()
                .filter(|&r| {
                    !is_output || (OUTPUT_MIN_SAMPLE_RATE..=OUTPUT_MAX_SAMPLE_RATE).contains(&r)
                })
                .collect();
            if !sample_rates.contains(&format.sample_rate) {
                sample_rates.push(format.sample_rate);
            }

            let mut default_period_hns: i64 = 0;
            let device_period_hns = if client
                .GetDevicePeriod(Some(&mut default_period_hns), None)
                .is_ok()
                && default_period_hns > 0
            {
                Some(default_period_hns)
            } else {
                None
            };

            let mut supported_formats = Vec::new();
            for sample_rate in sample_rates {
                let buffer_size = match format.buffer_size {
                    // Software stacks: substitute the device period expressed in frames
                    // at this sample rate.
                    SupportedBufferSize::Unknown => device_period_hns
                        .map(|p_hns| {
                            let frames = buffer_duration_to_frames(p_hns, sample_rate);
                            SupportedBufferSize::Range {
                                min: frames,
                                max: frames,
                            }
                        })
                        .unwrap_or(SupportedBufferSize::Unknown),
                    // Hardware stacks: report the hardware buffer size limits as-is.
                    other => other,
                };

                for sample_format in WAVEFORMATEXTENSIBLE_SAMPLE_FORMATS {
                    if let Some(waveformat) = config_to_waveformatextensible(
                        StreamConfig {
                            channels: format.channels,
                            sample_rate,
                            buffer_size: BufferSize::Default,
                        },
                        sample_format,
                    ) {
                        let usable = is_output
                            || is_format_supported(
                                client,
                                &waveformat.Format as *const Audio::WAVEFORMATEX,
                            )?;
                        if usable {
                            supported_formats.push(SupportedStreamConfigRange {
                                channels: format.channels,
                                min_sample_rate: sample_rate,
                                max_sample_rate: sample_rate,
                                buffer_size,
                                sample_format,
                            });
                        }
                    }
                }
            }
            Ok(supported_formats.into_iter())
        })
    }

    pub fn supported_input_configs(&self) -> Result<SupportedInputConfigs, Error> {
        if self.data_flow() == Audio::eCapture {
            self.supported_formats()
        // If it's an output device, assume no input formats.
        } else {
            Ok(vec![].into_iter())
        }
    }

    pub fn supported_output_configs(&self) -> Result<SupportedOutputConfigs, Error> {
        if self.data_flow() == Audio::eRender {
            self.supported_formats()
        // If it's an input device, assume no output formats.
        } else {
            Ok(vec![].into_iter())
        }
    }

    // We always create voices in shared mode, therefore all samples go through an audio
    // processor to mix them together.
    //
    // One format is guaranteed to be supported, the one returned by `GetMixFormat`.
    fn default_format(&self) -> Result<SupportedStreamConfig, Error> {
        // initializing COM because we call `CoTaskMemFree`
        com::try_com_initialized().map_err(Error::from)?;

        self.with_audio_client(|client| unsafe {
            let format_ptr = client
                .GetMixFormat()
                .map(WaveFormatExPtr)
                .context("Failed to get mix format")?;

            let mut config =
                format_from_waveformatex_ptr(format_ptr.0, client).ok_or_else(|| {
                    Error::with_message(
                        ErrorKind::UnsupportedConfig,
                        "Device audio format could not be mapped to a supported format",
                    )
                })?;

            if config.buffer_size == SupportedBufferSize::Unknown {
                let mut default_period_hns: i64 = 0;
                if client
                    .GetDevicePeriod(Some(&mut default_period_hns), None)
                    .is_ok()
                    && default_period_hns > 0
                {
                    let frames = buffer_duration_to_frames(default_period_hns, config.sample_rate);
                    config.buffer_size = SupportedBufferSize::Range {
                        min: frames,
                        max: frames,
                    };
                }
            }
            Ok(config)
        })
    }

    pub(crate) fn data_flow(&self) -> Audio::EDataFlow {
        match &self.device {
            DeviceHandle::DefaultOutput => Audio::eRender,
            DeviceHandle::DefaultInput => Audio::eCapture,
            DeviceHandle::Specific(device) => {
                let endpoint = Endpoint::from(device.clone());
                endpoint.data_flow()
            }
        }
    }

    pub fn default_input_config(&self) -> Result<SupportedStreamConfig, Error> {
        if self.data_flow() == Audio::eCapture {
            self.default_format()
        } else {
            Err(Error::with_message(
                ErrorKind::UnsupportedOperation,
                "Device does not support input",
            ))
        }
    }

    pub fn default_output_config(&self) -> Result<SupportedStreamConfig, Error> {
        let data_flow = self.data_flow();
        if data_flow == Audio::eRender {
            self.default_format()
        } else {
            Err(Error::with_message(
                ErrorKind::UnsupportedOperation,
                "Device does not support output",
            ))
        }
    }

    pub(crate) fn build_input_stream_raw_inner(
        &self,
        config: StreamConfig,
        sample_format: SampleFormat,
    ) -> Result<(StreamInner, Option<Audio::IMMDevice>), Error> {
        crate::validate_stream_config(&config)?;
        unsafe {
            // Making sure that COM is initialized.
            // It's not actually sure that this is required, but when in doubt do it.
            com::try_com_initialized().map_err(Error::from)?;

            // Declare the event before the client: failures after SetEventHandle
            // must release the client before closing its registered handle.
            let event = OwnedEvent::new().context("Failed to create event")?;

            // Obtaining a `IAudioClient` synchronously on the worker thread.
            let (audio_client, activated_default) = self
                .activate_stream_client()
                .context("Failed to build audio client")?;

            // No further range validation: IAudioClient::Initialize accepts any positive duration
            // in shared mode. The callback period is always GetDevicePeriod() regardless of what
            // is requested here; the value only affects ring-buffer latency.
            let buffer_duration = buffer_size_to_duration(&config.buffer_size, config.sample_rate);

            let mut stream_flags = DEFAULT_FLAGS;

            if self.data_flow() == Audio::eRender {
                stream_flags |= Audio::AUDCLNT_STREAMFLAGS_LOOPBACK;
            }

            // Computing the format and initializing the device.
            let waveformatex = {
                let format_attempt = config_to_waveformatextensible(config, sample_format)
                    .ok_or_else(|| {
                        Error::with_message(
                            ErrorKind::UnsupportedConfig,
                            "Stream configuration could not be converted to a compatible format",
                        )
                    })?;
                let share_mode = Audio::AUDCLNT_SHAREMODE_SHARED;

                // Finally, initializing the audio client
                audio_client
                    .Initialize(
                        share_mode,
                        stream_flags,
                        buffer_duration,
                        0,
                        &format_attempt.Format,
                        None,
                    )
                    .context("Failed to initialize audio client")?;

                format_attempt.Format
            };

            // obtaining the size of the samples buffer in number of frames
            let max_frames_in_buffer = audio_client
                .GetBufferSize()
                .context("Failed to get buffer size")?;

            let period_frames =
                shared_mode_period_frames(&audio_client, config.sample_rate, max_frames_in_buffer);

            // Registering the event that will be signalled whenever we need to read samples.
            audio_client
                .SetEventHandle(event.handle())
                .context("Failed to set event handle")?;

            // Building a `IAudioCaptureClient` that will be used to read captured samples.
            let capture_client = audio_client
                .GetService::<Audio::IAudioCaptureClient>()
                .context("Failed to get capture client")?;

            let client_flow = AudioClientFlow::Capture { capture_client };

            let audio_clock = audio_client
                .GetService::<Audio::IAudioClock>()
                .context("Failed to get audio clock")?;

            let stream_latency = {
                let hns = audio_client
                    .GetStreamLatency()
                    .context("Failed to get stream latency")?;
                Duration::from_nanos(hns.max(0) as u64 * 100)
            };

            Ok((
                StreamInner {
                    client_flow,
                    audio_clock,
                    audio_client,
                    playing: false,
                    max_frames_in_buffer,
                    period_frames,
                    bytes_per_frame: waveformatex.nBlockAlign,
                    config,
                    sample_format,
                    stream_latency,
                    #[cfg(debug_assertions)]
                    owner_thread: std::thread::current().id(),
                    event,
                },
                activated_default,
            ))
        }
    }

    pub(crate) fn build_output_stream_raw_inner(
        &self,
        config: StreamConfig,
        sample_format: SampleFormat,
    ) -> Result<(StreamInner, Option<Audio::IMMDevice>), Error> {
        crate::validate_stream_config(&config)?;
        unsafe {
            // Making sure that COM is initialized.
            // It's not actually sure that this is required, but when in doubt do it.
            com::try_com_initialized().map_err(Error::from)?;

            // Declare the event before the client: failures after SetEventHandle
            // must release the client before closing its registered handle.
            let event = OwnedEvent::new().context("Failed to create event")?;

            // Obtaining a `IAudioClient` synchronously on the worker thread.
            let (audio_client, activated_default) = self
                .activate_stream_client()
                .context("Failed to build audio client")?;

            // No further range validation: IAudioClient::Initialize accepts any positive duration
            // in shared mode. The callback period is always GetDevicePeriod() regardless of what
            // is requested here; the value only affects ring-buffer latency.
            let buffer_duration = buffer_size_to_duration(&config.buffer_size, config.sample_rate);

            // Computing the format and initializing the device.
            let waveformatex = {
                let format_attempt = config_to_waveformatextensible(config, sample_format)
                    .ok_or_else(|| {
                        Error::with_message(
                            ErrorKind::UnsupportedConfig,
                            "Stream configuration could not be converted to a compatible format",
                        )
                    })?;
                let share_mode = Audio::AUDCLNT_SHAREMODE_SHARED;

                // Finally, initializing the audio client
                audio_client
                    .Initialize(
                        share_mode,
                        DEFAULT_FLAGS
                            | Audio::AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
                            | Audio::AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
                        buffer_duration,
                        0,
                        &format_attempt.Format,
                        None,
                    )
                    .context("Failed to initialize audio client")?;

                format_attempt.Format
            };

            // Registering the event that will be signalled whenever we need to submit samples.
            audio_client
                .SetEventHandle(event.handle())
                .context("Failed to set event handle")?;

            // obtaining the size of the samples buffer in number of frames
            let max_frames_in_buffer = audio_client
                .GetBufferSize()
                .context("Failed to get buffer size")?;

            let period_frames =
                shared_mode_period_frames(&audio_client, config.sample_rate, max_frames_in_buffer);

            // Building a `IAudioRenderClient` that will be used to fill the samples buffer.
            let render_client = audio_client
                .GetService::<IAudioRenderClient>()
                .context("Failed to get render client")?;

            let client_flow = AudioClientFlow::Render { render_client };

            let audio_clock = audio_client
                .GetService::<Audio::IAudioClock>()
                .context("Failed to get audio clock")?;

            let stream_latency = {
                let hns = audio_client
                    .GetStreamLatency()
                    .context("Failed to get stream latency")?;
                Duration::from_nanos(hns.max(0) as u64 * 100)
            };

            Ok((
                StreamInner {
                    client_flow,
                    audio_clock,
                    audio_client,
                    playing: false,
                    max_frames_in_buffer,
                    period_frames,
                    bytes_per_frame: waveformatex.nBlockAlign,
                    config,
                    sample_format,
                    stream_latency,
                    #[cfg(debug_assertions)]
                    owner_thread: std::thread::current().id(),
                    event,
                },
                activated_default,
            ))
        }
    }
}

/// Compares the endpoint IDs of two `IMMDevice` objects without panicking on COM errors.
///
/// # Safety
/// Both devices must be valid, live `IMMDevice` COM objects in the current thread's apartment.
unsafe fn endpoint_ids_match(a: &Audio::IMMDevice, b: &Audio::IMMDevice) -> bool {
    let Ok(id_a) = a.GetId() else {
        return false;
    };
    let ga = ComString(id_a);
    let Ok(id_b) = b.GetId() else {
        return false;
    };
    let gb = ComString(id_b);
    if ga.0.is_null() || gb.0.is_null() {
        return false;
    }
    ga.0.as_wide() == gb.0.as_wide()
}

/// Compares the endpoint IDs of two `IMMDevice` objects.
///
/// # Safety
///
/// Both devices must be valid, live `IMMDevice` COM objects.
unsafe fn endpoint_ids_equal(a: &Audio::IMMDevice, b: &Audio::IMMDevice) -> bool {
    let ga = ComString(a.GetId().expect("cpal: GetId failure"));
    let gb = ComString(b.GetId().expect("cpal: GetId failure"));
    if ga.0.is_null() || gb.0.is_null() {
        return ga.0.is_null() && gb.0.is_null();
    }
    ga.0.as_wide() == gb.0.as_wide()
}

/// Hashes the endpoint ID of an `IMMDevice` into `state` without allocating.
///
/// # Safety
/// `device` must be a valid, live `IMMDevice` COM object.
unsafe fn hash_endpoint_id<H: std::hash::Hasher>(device: &Audio::IMMDevice, state: &mut H) {
    let g = ComString(device.GetId().expect("cpal: GetId failure"));
    if g.0.is_null() {
        return;
    }
    for &w in g.0.as_wide() {
        w.hash(state);
    }
}

// Equality and hashing use stable identifiers only.
impl PartialEq for Device {
    fn eq(&self, other: &Device) -> bool {
        match (&self.device, &other.device) {
            (DeviceHandle::DefaultOutput, DeviceHandle::DefaultOutput)
            | (DeviceHandle::DefaultInput, DeviceHandle::DefaultInput) => true,
            (DeviceHandle::Specific(a), DeviceHandle::Specific(b)) => {
                // SAFETY: both IMMDevice handles are valid for the lifetime of their Device.
                unsafe { endpoint_ids_equal(a, b) }
            }
            _ => false,
        }
    }
}

impl Eq for Device {}

impl std::hash::Hash for Device {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match &self.device {
            DeviceHandle::DefaultOutput | DeviceHandle::DefaultInput => {
                mem::discriminant(&self.device).hash(state);
            }
            DeviceHandle::Specific(device) => {
                // SAFETY: the IMMDevice handle is valid for the Device's lifetime.
                unsafe { hash_endpoint_id(device, state) }
            }
        }
    }
}

impl fmt::Display for Device {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let desc = self.description().map_err(|_| fmt::Error)?;
        f.write_str(desc.name())
    }
}

impl fmt::Debug for Device {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("Device")
            .field("device", &self.device)
            .field("description", &self.description())
            .finish()
    }
}

impl From<Audio::IMMDevice> for Endpoint {
    fn from(device: Audio::IMMDevice) -> Self {
        unsafe {
            let endpoint = immendpoint_from_immdevice(device);
            Endpoint { endpoint }
        }
    }
}

impl Endpoint {
    fn data_flow(&self) -> Audio::EDataFlow {
        unsafe { data_flow_from_immendpoint(&self.endpoint) }
    }
}

// MMDevice interfaces must never be cached across COM apartments. Create the
// enumerator in the calling thread, and keep all returned devices/iterators there.
pub(super) fn get_enumerator() -> Result<Audio::IMMDeviceEnumerator, windows::core::Error> {
    com::try_com_initialized()?;
    unsafe { Com::CoCreateInstance(&Audio::MMDeviceEnumerator, None, Com::CLSCTX_ALL) }
}

/// Resolves the current default audio endpoint for `flow` in the calling thread's COM apartment.
fn resolve_default_endpoint(flow: Audio::EDataFlow) -> Result<Audio::IMMDevice, Error> {
    let enumerator = get_enumerator().map_err(Error::from)?;
    unsafe {
        enumerator
            .GetDefaultAudioEndpoint(flow, Audio::eConsole)
            .map_err(|e| {
                if e.code() == Foundation::ERROR_NOT_FOUND.to_hresult() {
                    Error::with_message(ErrorKind::DeviceNotAvailable, "Default device not found")
                } else {
                    Error::from(e)
                }
            })
    }
}

/// Returns the current default audio endpoint for `flow`, or `None` if none exists.
///
/// Creates a thread-local enumerator in the calling thread's COM apartment.
pub(super) fn current_default_endpoint(flow: Audio::EDataFlow) -> Option<Audio::IMMDevice> {
    resolve_default_endpoint(flow).ok()
}

// `windows` 0.62 implements `Drop` for `PROPVARIANT` via `PropVariantClear(self)`.
// Assert this at compile time so a future `windows` upgrade that removes `Drop`
// cannot silently leak property allocations, while avoiding redundant manual clears.
const _: () = assert!(mem::needs_drop::<StructuredStorage::PROPVARIANT>());

// Helper function to query a DWORD property from a WASAPI device property store
unsafe fn get_property_u32(
    property_store: &IPropertyStore,
    property_key: *const PROPERTYKEY,
) -> Option<u32> {
    let property_value = property_store.GetValue(property_key).ok()?;
    let prop_variant = &property_value.Anonymous.Anonymous;

    // Check if it's a UI4 (unsigned 32-bit integer)
    if prop_variant.vt != VT_UI4 {
        return None;
    }

    Some(prop_variant.Anonymous.ulVal)
}

// Helper function to query a string property from a WASAPI device property store
unsafe fn get_property_string(
    property_store: &IPropertyStore,
    property_key: *const PROPERTYKEY,
) -> Option<String> {
    let property_value = property_store.GetValue(property_key).ok()?;
    let prop_variant = &property_value.Anonymous.Anonymous;

    // Read the string from the union data field, expecting a *const u16.
    if prop_variant.vt != VT_LPWSTR {
        return None;
    }
    let ptr_utf16 = prop_variant.Anonymous.pwszVal.as_ptr();
    if ptr_utf16.is_null() {
        return None;
    }

    // Find the length of the null-terminated string with a safety limit
    const MAX_STRING_LEN: usize = 32768; // 32K characters should be more than enough
    let mut len = 0;
    while len < MAX_STRING_LEN && *ptr_utf16.add(len) != 0 {
        len += 1;
    }

    // If we hit the limit, the string is likely malformed (not null-terminated)
    if len >= MAX_STRING_LEN {
        return None;
    }

    // Create the utf16 slice and convert it into a string.
    let string_slice = slice::from_raw_parts(ptr_utf16, len);
    let os_string: OsString = OsStringExt::from_wide(string_slice);
    match os_string.into_string() {
        Ok(string) => Some(string),
        Err(os_string) => Some(os_string.to_string_lossy().into()),
    }
}

/// WASAPI implementation for `Devices`.
pub struct Devices {
    collection: Audio::IMMDeviceCollection,
    total_count: u32,
    next_item: u32,
}

impl Devices {
    pub fn new() -> Result<Self, Error> {
        unsafe {
            // can fail because of wrong parameters (should never happen) or out of memory
            let collection = get_enumerator()
                .context("Failed to create device enumerator")?
                .EnumAudioEndpoints(Audio::eAll, Audio::DEVICE_STATE_ACTIVE)
                .context("Failed to enumerate audio endpoints")?;

            let count = collection
                .GetCount()
                .context("Failed to get device count")?;

            Ok(Self {
                collection,
                total_count: count,
                next_item: 0,
            })
        }
    }
}

// The IMMDeviceCollection iterator stays in the apartment that created it.

impl Iterator for Devices {
    type Item = Device;

    fn next(&mut self) -> Option<Self::Item> {
        if self.next_item >= self.total_count {
            return None;
        }

        let idx = self.next_item;
        self.next_item += 1;
        unsafe {
            self.collection
                .Item(idx)
                .ok()
                .map(Self::Item::from_immdevice)
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let num = self.total_count - self.next_item;
        let num = num as usize;
        (num, Some(num))
    }
}

pub fn default_input_device() -> Option<Device> {
    // Detect if a default input device exists before creating a `Device` for it.
    current_default_endpoint(Audio::eCapture).map(|_| Device::default_input())
}

pub fn default_output_device() -> Option<Device> {
    // Detect if a default output device exists before creating a `Device` for it.
    current_default_endpoint(Audio::eRender).map(|_| Device::default_output())
}

impl From<Audio::EDataFlow> for DeviceDirection {
    fn from(data_flow: Audio::EDataFlow) -> Self {
        if data_flow == Audio::eCapture {
            DeviceDirection::Input
        } else if data_flow == Audio::eRender {
            DeviceDirection::Output
        } else {
            DeviceDirection::Unknown
        }
    }
}

// Sample rate range supported by the Media Foundation Resampler MFT used by AUTOCONVERTPCM.
const OUTPUT_MIN_SAMPLE_RATE: SampleRate = 8_000;
const OUTPUT_MAX_SAMPLE_RATE: SampleRate = 384_000;

// Formats encodable as WAVEFORMATEXTENSIBLE. U8/I16 map to WAVE_FORMAT_PCM; the rest use
// WAVE_FORMAT_EXTENSIBLE. Unsigned formats wider than 8 bits are omitted: KSDATAFORMAT_SUBTYPE_PCM
// is always signed for 16-bit and wider, so submitting unsigned data would produce a DC offset.
const WAVEFORMATEXTENSIBLE_SAMPLE_FORMATS: [SampleFormat; 7] = [
    SampleFormat::U8,
    SampleFormat::I16,
    SampleFormat::I24,
    SampleFormat::I32,
    SampleFormat::I64,
    SampleFormat::F32,
    SampleFormat::F64,
];

// Turns a `Format` into a `WAVEFORMATEXTENSIBLE`.
//
// Returns `None` if the WAVEFORMATEXTENSIBLE does not support the given format.
fn config_to_waveformatextensible(
    config: StreamConfig,
    sample_format: SampleFormat,
) -> Option<Audio::WAVEFORMATEXTENSIBLE> {
    let format_tag = match sample_format {
        SampleFormat::U8 | SampleFormat::I16 => Audio::WAVE_FORMAT_PCM,

        SampleFormat::I24
        | SampleFormat::I32
        | SampleFormat::I64
        | SampleFormat::F32
        | SampleFormat::F64 => KernelStreaming::WAVE_FORMAT_EXTENSIBLE,

        _ => return None,
    };
    let channels = config.channels;
    let sample_rate = config.sample_rate;
    let sample_bytes = sample_format.sample_size() as u16;
    let avg_bytes_per_sec = u32::from(channels) * sample_rate * u32::from(sample_bytes);
    let block_align = channels * sample_bytes;
    // wBitsPerSample is the container word size; wValidBitsPerSample is the actual bit depth.
    // For I24 the container is 32 bits (sample_size() == 4) but only 24 bits are significant.
    let container_bits = 8 * sample_bytes;
    let valid_bits = sample_format.bits_per_sample() as u16;

    let cb_size = if format_tag == Audio::WAVE_FORMAT_PCM {
        0
    } else {
        let extensible_size = mem::size_of::<Audio::WAVEFORMATEXTENSIBLE>();
        let ex_size = mem::size_of::<Audio::WAVEFORMATEX>();
        (extensible_size - ex_size) as u16
    };

    let waveformatex = Audio::WAVEFORMATEX {
        wFormatTag: format_tag as u16,
        nChannels: channels,
        nSamplesPerSec: sample_rate,
        nAvgBytesPerSec: avg_bytes_per_sec,
        nBlockAlign: block_align,
        wBitsPerSample: container_bits,
        cbSize: cb_size,
    };

    // CPAL does not care about speaker positions, so pass audio right through.
    let channel_mask = KernelStreaming::KSAUDIO_SPEAKER_DIRECTOUT;

    let sub_format = match sample_format {
        SampleFormat::U8
        | SampleFormat::I16
        | SampleFormat::I24
        | SampleFormat::I32
        | SampleFormat::I64 => KernelStreaming::KSDATAFORMAT_SUBTYPE_PCM,

        SampleFormat::F32 | SampleFormat::F64 => Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
        _ => return None,
    };

    let waveformatextensible = Audio::WAVEFORMATEXTENSIBLE {
        Format: waveformatex,
        Samples: Audio::WAVEFORMATEXTENSIBLE_0 {
            wValidBitsPerSample: valid_bits,
        },
        dwChannelMask: channel_mask,
        SubFormat: sub_format,
    };

    Some(waveformatextensible)
}

/// Get the default device period in frames for a shared-mode stream.
fn shared_mode_period_frames(
    audio_client: &Audio::IAudioClient,
    sample_rate: SampleRate,
    max_frames_in_buffer: FrameCount,
) -> FrameCount {
    let mut default_period = 0i64;
    if unsafe { audio_client.GetDevicePeriod(Some(&mut default_period), None) }.is_ok()
        && default_period > 0
    {
        buffer_duration_to_frames(default_period, sample_rate)
    } else {
        max_frames_in_buffer
    }
}

fn buffer_size_to_duration(buffer_size: &BufferSize, sample_rate: SampleRate) -> i64 {
    match buffer_size {
        // Round: a frame count and its 100ns duration are not exact multiples, so truncating here
        // and again on the way back drops common sizes (512, 1024, ...) by one frame.
        BufferSize::Fixed(frames) => {
            let rate = sample_rate as i64;
            (*frames as i64 * (1_000_000_000 / 100) + rate / 2) / rate
        }
        BufferSize::Default => 0,
    }
}

fn buffer_duration_to_frames(buffer_duration: i64, sample_rate: SampleRate) -> FrameCount {
    ((buffer_duration * sample_rate as i64 * 100 + 500_000_000) / 1_000_000_000) as FrameCount
}
