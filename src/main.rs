// Magma: lightweight controller for the local Basalt server (start/stop, status, launch settings).
#![cfg_attr(windows, windows_subsystem = "windows")]

#[allow(dead_code)]
mod api;
#[allow(dead_code)] // for the window of the chat
mod attach;
mod autotest;
mod catalog;
#[allow(dead_code)] // for the window of the chat
mod chat;
mod cli;
mod config;
mod controller;
mod download;
mod family;
#[allow(dead_code)] // for the window of the chat
mod folder;
mod github;
#[allow(dead_code)] // for the window of the chat
mod history;
mod i18n;
mod launcher;
#[allow(dead_code)] // for the window of the chat
mod markdown;
#[allow(dead_code)] // for the window of the chat
mod math;
mod memory;
mod platform;
mod probe;
mod recommend;
mod setup;
mod ui;
mod updater;
mod versions;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if cli::is_cli(args.first().map(String::as_str)) {
        platform::attach_console();
        std::process::exit(cli::run(&args));
    }
    updater::wait_for_old(&args);
    // --snapshot FILE.png: saves a screenshot of the window and exits (to review the look)
    let snapshot = args
        .iter()
        .position(|a| a == "--snapshot")
        .and_then(|i| args.get(i + 1))
        .map(std::path::PathBuf::from);
    let _guard = if snapshot.is_none() {
        match platform::single_instance() {
            Some(g) => Some(g),
            None => {
                platform::show_other_instance();
                return;
            }
        }
    } else {
        None
    };
    if snapshot.is_none() {
        updater::clean_up();
    }
    ui::run(snapshot);
}
