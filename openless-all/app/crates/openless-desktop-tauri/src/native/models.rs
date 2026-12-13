use super::{argument, reply};
use crate::commands::{self, CoreState, UpdateChannel};
use openless_core::{
    credential_accounts::credential_key, deepseek_suite::{DeepSeekSuiteConfig, CONFIG_ACCOUNT, ENDPOINT},
    ChannelKind, LocalAsrActivationRequest, LocalAsrRuntime, LocalAsrTarget, OpenLessBackend,
};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::UpdaterExt;

pub(super) async fn dispatch(app: &AppHandle, command: &str, args: &Value) -> Result<Value, String> {
    let core: CoreState<'_> = app.state();
    match command {
        "desktop_about" => Ok(json!({"version":crate::hooks::hooks().app_version(), "os":std::env::consts::OS, "arch":std::env::consts::ARCH})),
        "desktop_check_update" => check_update(app, argument(args,"channel")?).await,
        "desktop_deepseek_status" | "desktop_deepseek_save" => {
            suite(&core, (command == "desktop_deepseek_save").then_some(args)).await
        }
        "desktop_model_catalog" => {
            let (models, status) = match args["runtime"].as_str() {
                Some("sherpa_onnx") => (
                    reply(commands::sherpa_onnx_asr_catalog(app.state()).await)?,
                    reply(commands::sherpa_onnx_asr_status(app.state()).await)?,
                ),
                Some("foundry") if cfg!(windows) => (
                    reply(commands::foundry_local_asr_catalog(app.state()).await)?,
                    reply(commands::foundry_local_asr_status(app.state()).await)?,
                ),
                _ => return Err("Unsupported local ASR runtime".into()),
            };
            let settings = commands::local_asr_get_settings(core).await?;
            Ok(json!({"models":models,"status":status,"mirror":settings.mirror,"root":settings.models_root_dir}))
        }
        "desktop_model_action" | "desktop_model_download" | "desktop_model_cancel" => {
            let runtime: LocalAsrRuntime = argument(args,"runtime")?;
            let sherpa = runtime == LocalAsrRuntime::SherpaOnnx;
            if !sherpa && !(cfg!(windows) && runtime == LocalAsrRuntime::Foundry) {
                return Err("Unsupported local ASR runtime".into());
            }
            let action = match command {
                "desktop_model_download" => "download",
                "desktop_model_cancel" => "cancel",
                _ => args["action"].as_str().unwrap_or_default(),
            };
            let id = || argument::<String>(args,"modelAlias");
            match action {
                "download" if sherpa => commands::sherpa_onnx_asr_download_model(core,id()?,argument(args,"mirror")?).await?,
                "download" => commands::foundry_local_asr_download(core,id()?).await?,
                "cancel" if sherpa => commands::sherpa_onnx_asr_cancel_download(core,id()?).await?,
                "cancel" => commands::foundry_local_asr_cancel_prepare(core).await?,
                "activate" => {
                    let target = LocalAsrTarget::parse(runtime,id()?).map_err(|e| e.to_string())?;
                    let provider_id = if sherpa {"sherpa-onnx-local"} else {"foundry-local-whisper"};
                    commands::local_asr_activate(core,LocalAsrActivationRequest{target,provider_id:provider_id.into()}).await?;
                }
                "select" if sherpa => commands::sherpa_onnx_asr_set_model(core,id()?).await?,
                "select" => commands::foundry_local_asr_set_model(core,id()?).await?,
                "delete" if sherpa => commands::sherpa_onnx_asr_delete_model(core,id()?).await?,
                "delete" => commands::foundry_local_asr_delete_model(core,id()?).await?,
                "reveal" if sherpa => commands::sherpa_onnx_asr_reveal_model_dir(core,id()?).await?,
                "reveal" => commands::foundry_local_asr_reveal_model_dir(core,id()?).await?,
                "load" if sherpa => {commands::sherpa_onnx_asr_prepare(core,id()?).await?;}
                "load" => {commands::foundry_local_asr_prepare(core,id()?).await?;}
                "release" if sherpa => commands::sherpa_onnx_asr_release(core).await?,
                "release" => commands::foundry_local_asr_release(core).await?,
                "mirror" => commands::local_asr_set_mirror(core,argument(args,"mirror")?).await?,
                "language" if sherpa => commands::sherpa_onnx_asr_set_language_hint(core,argument(args,"languageHint")?).await?,
                "language" => commands::foundry_local_asr_set_language_hint(core,argument(args,"languageHint")?).await?,
                "source" if !sherpa => commands::foundry_local_asr_set_runtime_source(core,argument(args,"source")?).await?,
                "keep" if !sherpa => commands::foundry_local_asr_set_keep_loaded_secs(core,argument(args,"seconds")?).await?,
                "root" => commands::local_asr_reveal_models_root(core).await?,
                _ => return Err("Unknown local ASR action".into()),
            }
            Ok(Value::Null)
        }
        _ => Err("Unknown desktop model request".into()),
    }
}

async fn read(core:&OpenLessBackend, account:&str, channel:Option<&str>) -> Result<Option<openless_core::SecretValue>,String> {
    let key = credential_key(account,channel.map(str::to_owned)).map_err(|e|e.to_string())?;
    core.read_credential(key).await.map_err(|e|e.to_string())
}

async fn official_endpoint(core:&OpenLessBackend,id:&str) -> Result<Option<url::Url>,String> {
    let stored = read(core,"ark.endpoint",Some(id)).await?;
    let raw = stored.as_ref().map(|value|value.expose_secret()).filter(|s| !s.is_empty()).unwrap_or(ENDPOINT);
    Ok(url::Url::parse(raw).ok().filter(|url| {
        url.scheme()=="https" && url.host_str()==Some("api.deepseek.com") && url.port().is_none()
            && url.username().is_empty() && url.password().is_none() && url.query().is_none() && url.fragment().is_none()
            && matches!(url.path(),"/"|"/v1"|"/v1/")
    }))
}

async fn reusable_key(core:&OpenLessBackend) -> Result<Option<openless_core::SecretValue>,String> {
    let mut channels = core.list_channels(ChannelKind::Llm).await.map_err(|e|e.to_string())?;
    channels.sort_by_key(|channel|channel.order);
    for channel in channels.into_iter().filter(|c|c.enabled && c.provider_type=="deepseek") {
        let id = &channel.id;
        let Some(endpoint)=official_endpoint(core,id).await? else {continue};
        let Some(key)=read(core,"ark.api_key",Some(id)).await? else {continue};
        if key.expose_secret().trim().is_empty() {continue;}
        let current = core.list_channels(ChannelKind::Llm).await.map_err(|e|e.to_string())?;
        if current.iter().any(|c| c.id==channel.id && c.enabled && c.provider_type=="deepseek") && official_endpoint(core,id).await?.as_ref()==Some(&endpoint) {
            return Ok(Some(key));
        }
    }
    Ok(None)
}

// The helper receives only the voice and presence flag. Keep credential migration in the host.
async fn suite(core:&OpenLessBackend, edit:Option<&Value>) -> Result<Value,String> {
    static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard=LOCK.lock().await;
    let mut stored=read(core,CONFIG_ACCOUNT,None).await?;
    let mut config=DeepSeekSuiteConfig::default();
    let mut changed=false;
    if stored.is_none() && edit.is_none() {
        if let Some(key)=reusable_key(core).await? {
            stored=read(core,CONFIG_ACCOUNT,None).await?;
            if stored.is_none() {
                config.api_key=key.expose_secret().trim().to_owned();
                changed=true;
            }
        }
    }
    if let Some(raw)=stored { config=DeepSeekSuiteConfig::parse(raw.expose_secret()).map_err(|e|e.to_string())?; }
    if let Some(args)=edit {
        if args["clear"]==true { config=DeepSeekSuiteConfig::default(); }
        else {
            config.voice=argument(args,"voice")?;
            if !matches!(config.voice.as_str(),"tide"|"stella") {return Err("Unknown DeepSeek voice".into());}
            if let Some(key)=args["apiKey"].as_str() { config.api_key=key.trim().to_owned(); }
            if !config.configured() {return Err("DeepSeek API key required".into());}
        }
        changed=true;
    }
    if changed {
        let key=credential_key(CONFIG_ACCOUNT,None).map_err(|e|e.to_string())?;
        let data=serde_json::to_string(&config).map_err(|e|e.to_string())?;
        core.set_credential(key,openless_core::SecretValue::new(data)).await.map_err(|e|e.to_string())?;
    }
    Ok(json!({"configured":config.configured(),"voice":config.voice}))
}

async fn check_update(app:&AppHandle, channel:UpdateChannel) -> Result<Value,String> {
    use openless_tauri_shared::update_source;
    let timeout=std::time::Duration::from_secs(10);
    let endpoint=url::Url::parse(&update_source::endpoint_template(channel)).map_err(|e|e.to_string())?;
    let updater=app.updater_builder().timeout(timeout).endpoints(vec![endpoint]).map_err(|e|e.to_string())?.build().map_err(|e|e.to_string())?;
    let (cdn,github)=tokio::join!(updater.check(),async {
        let manifest=tokio::time::timeout(timeout,update_source::github_manifest(channel)).await.map_err(|e|e.to_string())??;
        updater.restore_update(manifest).map_err(|e|e.to_string())
    });
    let update=match (cdn,github) {
        (Ok(Some(left)),Ok(Some(right))) => {
            let a=semver::Version::parse(&left.version).map_err(|e|e.to_string())?;
            let b=semver::Version::parse(&right.version).map_err(|e|e.to_string())?;
            Some(if a.cmp_precedence(&b).is_lt() {right} else {left})
        }
        (Ok(Some(update)),_)|(_,Ok(Some(update)))=>Some(update),
        (Err(error),Err(_)) => return Err(error.to_string()),
        _=>None,
    };
    Ok(json!({"version":update.map(|item|item.version),"channel":channel}))
}
