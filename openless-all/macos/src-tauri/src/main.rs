fn main() {
    openless_tauri_shared::build_identity::initialize(option_env!("OPENLESS_BUILD_ID"));
    openless_macos_lib::run();
}
