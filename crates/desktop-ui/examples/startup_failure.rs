//! Run on a graphical host. Each native event loop must run on its own main thread.
use std::{
    process::{Command, ExitCode},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const RETURNED: u8 = 17;

fn main() -> anyhow::Result<ExitCode> {
    let Some(scenario) = std::env::args().nth(1) else {
        for scenario in ["synchronous", "background"] {
            let status = Command::new(std::env::current_exe()?)
                .arg(scenario)
                .status()?;
            // A native framework that exits the process itself can report
            // success without ever returning control to our launcher.
            anyhow::ensure!(
                status.code() == Some(RETURNED.into()),
                "{scenario} exit {status}"
            );
        }
        return Ok(ExitCode::SUCCESS);
    };
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(20));
        eprintln!("native event loop did not return after startup failure");
        std::process::exit(2);
    });
    match scenario.as_str() {
        "synchronous" => {
            let stopped = Arc::new(AtomicBool::new(false));
            let cleanup = stopped.clone();
            gpui::Application::new().run(move |cx| {
                cx.on_app_quit(move |_| {
                    cleanup.store(true, Ordering::Release);
                    std::future::ready(())
                })
                .detach();
                cx.stop_event_loop();
            });
            anyhow::ensure!(stopped.load(Ordering::Acquire), "shutdown callback skipped");
        }
        "background" => {
            let (messages, _inbox) = async_channel::bounded(1);
            let result = openless_ui::bootstrap(
                messages,
                Some(openless_core::CliIntent::ToggleDictation),
                || anyhow::bail!("synthetic startup failure"),
            );
            assert_eq!(result.unwrap_err().to_string(), "synthetic startup failure");
        }
        _ => anyhow::bail!("unknown startup scenario"),
    }
    Ok(ExitCode::from(RETURNED))
}
