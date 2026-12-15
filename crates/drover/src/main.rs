#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod cli;
mod embedded;
#[cfg(windows)]
mod gui;
#[cfg(windows)]
mod windows_env;

use std::path::PathBuf;
use std::process::ExitCode;

use drover_common::install::{install_to_dirs, uninstall_from_dirs};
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

fn resolve_target_dirs(explicit_dirs: Vec<PathBuf>) -> Result<Vec<PathBuf>, String> {
    if !explicit_dirs.is_empty() {
        for dir in &explicit_dirs {
            if !dir.is_dir() {
                return Err(format!("target directory does not exist: {}", dir.display()));
            }
        }
        return Ok(explicit_dirs);
    }

    #[cfg(windows)]
    {
        let found = windows_env::find_discord_dirs();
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
        CliAction::Install { proxy, dirs } => {
            attach_parent_console();
            let target_dirs = resolve_target_dirs(dirs)?;
            ensure_discord_not_running()?;

            let options = DroverOptions {
                proxy: proxy.map_or_else(String::new, |p| p.format_proxy_url()),
            };
            let errors = install_to_dirs(&target_dirs, &options, &embedded_assets());
            if errors.is_empty() {
                for dir in &target_dirs {
                    println!("Installed into {}", dir.display());
                }
                Ok(0)
            } else {
                let paths: Vec<String> = errors.iter().map(|p| p.display().to_string()).collect();
                Err(format!("failed to write: {}", paths.join(", ")))
            }
        }
        CliAction::Uninstall { dirs } => {
            attach_parent_console();
            let target_dirs = resolve_target_dirs(dirs)?;
            ensure_discord_not_running()?;

            let errors = uninstall_from_dirs(&target_dirs);
            if errors.is_empty() {
                for dir in &target_dirs {
                    println!("Uninstalled from {}", dir.display());
                }
                Ok(0)
            } else {
                let paths: Vec<String> = errors.iter().map(|p| p.display().to_string()).collect();
                Err(format!("failed to remove: {}", paths.join(", ")))
            }
        }
    }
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
