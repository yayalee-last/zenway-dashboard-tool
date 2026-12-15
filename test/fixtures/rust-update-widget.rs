#![windows_subsystem = "windows"]

use std::{fs, path::Path, thread, time::Duration};

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--parent") {
        for _ in 0..600 {
            if Path::new("exit-parent").exists() {
                return;
            }
            thread::sleep(Duration::from_millis(25));
        }
        return;
    }
    let mode = fs::read_to_string("zentao-mcp.exe").unwrap();
    fs::write(format!("started-{mode}"), "ok").unwrap();
    if mode == "new" {
        thread::sleep(Duration::from_secs(2));
    }
}
