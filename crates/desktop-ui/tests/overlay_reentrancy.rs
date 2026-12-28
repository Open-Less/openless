use openless_adapters_storage::filesystem;

fn main() {
    filesystem::install();
    openless_ui::overlay_selftest::run();
}
