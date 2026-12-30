#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod cli;
mod embedded;
#[cfg(windows)]
mod gui;
#[cfg(windows)]
mod windows_env;

use std::path::PathBuf;
use std::process::ExitCode;

use drover_common::install::{install_targets, install_to_roots, uninstall_from_roots};
use drover_common::options::DroverOptions;

use crate::cli::{CliAction, parse_args, usage_text, version_text};
use crate::embedded::embedded_assets;

#[cfg(windows)]
fn attach_parent_console() {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(windows))]
fn attach_parent_console() {}

fn resolve_roots(explicit_dirs: Vec<PathBuf>) -> Result<Vec<PathBuf>, String> {
    if !explicit_dirs.is_empty() {
        for dir in &explicit_dirs {
            if install_targets(vec![dir.clone()]).is_empty() {
                return Err(format!("no Discord installation in {}", dir.display()));
            }
        }
        return Ok(install_targets(explicit_dirs));
    }

    #[cfg(windows)]
    {
        let found = windows_env::find_discord_roots();
        if found.is_empty() {
            Err("no Discord installations were found".to_string())
        } else {
            Ok(found)
        }
    }

    #[cfg(not(windows))]
    {
        Err("auto-discovery is only supported on Windows; pass --dir <path>".to_string())
    }
}

fn ensure_discord_not_running() -> Result<(), String> {
    #[cfg(windows)]
    if windows_env::is_discord_running() {
        return Err(
            "Discord is currently running; please close Discord completely first".to_string(),
        );
    }
    Ok(())
}

fn run_cli(action: CliAction) -> Result<i32, String> {
    match action {
        CliAction::Gui => {
            #[cfg(windows)]
            {
                Ok(gui::run())
            }
            #[cfg(not(windows))]
            {
                print!("{}", usage_text());
                Ok(0)
            }
        }
        CliAction::Help => {
            attach_parent_console();
            print!("{}", usage_text());
            Ok(0)
        }
        CliAction::Version => {
            attach_parent_console();
            println!("{}", version_text());
            Ok(0)
        }
        CliAction::Install { proxy, udp, dirs } => {
            attach_parent_console();
            let roots = resolve_roots(dirs)?;
            ensure_discord_not_running()?;

            let options = DroverOptions {
                proxy: proxy.map_or_else(String::new, |p| p.format_proxy_url()),
                proxy_udp: udp,
            };
            let errors = install_to_roots(&roots, &options, &embedded_assets());
            report("Installed into", &roots, &errors)
        }
        CliAction::Uninstall { dirs } => {
            attach_parent_console();
            let roots = resolve_roots(dirs)?;
            ensure_discord_not_running()?;
            report("Uninstalled from", &roots, &uninstall_from_roots(&roots))
        }
    }
}

fn report(done: &str, roots: &[PathBuf], errors: &[String]) -> Result<i32, String> {
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    for root in roots {
        println!("{done} {}", root.display());
    }
    Ok(0)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let action = match parse_args(&args) {
        Ok(a) => a,
        Err(err) => {
            attach_parent_console();
            eprintln!("error: {err}");
            eprintln!("Try `drover --help` for usage.");
            return ExitCode::from(2);
        }
    };

    match run_cli(action) {
        Ok(0) => ExitCode::SUCCESS,
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}
