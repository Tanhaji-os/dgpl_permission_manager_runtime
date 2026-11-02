mod prompt_ui;
mod manager_ui;
mod tray_icons;
mod tray;
mod daemon;
mod cli;

fn main() {
    cli::CliHandler::run();
}

