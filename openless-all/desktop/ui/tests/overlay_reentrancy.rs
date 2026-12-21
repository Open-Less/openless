#[path = "../../../app/hosts/filesystem.rs"]
mod filesystem;

fn main() {
    filesystem::install();
    openless_ui::overlay_selftest::run();
}
