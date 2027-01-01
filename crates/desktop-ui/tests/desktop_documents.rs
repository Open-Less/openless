use openless_application::desktop_files::{
    InterfaceBoot, Typography, onboarding, update_onboarding,
};
use serde_json::json;

#[test]
fn desktop_preferences_preserve_other_clients_fields_and_refuse_damaged_sources() {
    openless_adapters_storage::filesystem::install();
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let path = dir.join("desktop-onboarding.json");
    let saved =
        json!({"finished":false,"tutorials":{"desktop-guide":{"revision":9}},"future":[42]});
    std::fs::write(&path, saved.to_string()).unwrap();
    update_onboarding(dir, |value| value["finished"] = true.into()).unwrap();
    let mut expected = saved;
    expected["finished"] = true.into();
    assert_eq!(onboarding(dir).unwrap(), expected);
    std::fs::write(&path, b"{").unwrap();
    assert!(update_onboarding(dir, |value| value["finished"] = false.into()).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"{");

    let mut fonts = serde_json::to_value(Typography::default()).unwrap();
    fonts["fonts"]["future"] = "display".into();
    fonts["extension"] = true.into();
    std::fs::write(dir.join("typography.json"), fonts.to_string()).unwrap();
    Typography::default().write(dir).unwrap();
    assert_eq!(
        serde_json::to_value(Typography::read(dir).unwrap().unwrap()).unwrap(),
        fonts
    );

    let boot = InterfaceBoot {
        locale: "zh-CN".into(),
    };
    boot.write(dir).unwrap();
    assert_eq!(InterfaceBoot::load(dir), Some(boot.clone()));
    let file = dir.join("interface-boot.json");
    std::fs::write(&file, br#"{"locale":"zh-CN","scale":"large"}"#).unwrap();
    assert_eq!(InterfaceBoot::load(dir), Some(boot));
    for data in [
        br#"{"locale":"en","scale":"giant"}"#.to_vec(),
        vec![b' '; 513],
    ] {
        std::fs::write(&file, data).unwrap();
        assert!(InterfaceBoot::load(dir).is_none());
    }
}
