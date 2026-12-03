//! Shared low-memory `DeviceDescriptor` for all wgpu devices.

use wgpu::{DeviceDescriptor, Limits, MemoryHints};

const MAX_TEXTURE_DIMENSION_2D: u32 = 8192;

/// eframe 窗口与原生 layer-shell 胶囊共用的一份设备描述。
pub fn device_descriptor() -> DeviceDescriptor<'static> {
    DeviceDescriptor {
        label: Some("openless-wgpu-device"),
        required_limits: Limits {
            max_texture_dimension_2d: MAX_TEXTURE_DIMENSION_2D,
            ..Limits::default()
        },
        memory_hints: MemoryHints::MemoryUsage,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_descriptor_prefers_memory_usage_over_performance() {
        assert!(
            matches!(device_descriptor().memory_hints, MemoryHints::MemoryUsage),
            "Performance hints reserve a 128 MiB device block per process"
        );
    }

    #[test]
    fn device_descriptor_still_covers_4k_surfaces() {
        assert_eq!(
            device_descriptor().required_limits.max_texture_dimension_2d,
            MAX_TEXTURE_DIMENSION_2D
        );
        const { assert!(MAX_TEXTURE_DIMENSION_2D >= 3840) };
    }

    #[test]
    fn device_descriptor_asks_for_no_optional_features() {
        assert!(device_descriptor().required_features.is_empty());
    }
}
