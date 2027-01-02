#![forbid(unsafe_code)]
#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    match macos::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("OpenLess could not start ({reason})");
            std::process::ExitCode::FAILURE
        }
    }
}
#[cfg(not(target_os = "macos"))]
fn main() -> std::process::ExitCode {
    eprintln!("OpenLess requires a supported desktop host.");
    std::process::ExitCode::FAILURE
}
