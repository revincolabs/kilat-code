// Desktop entry (only for trying the app on a computer); phones start in lib.rs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    kilat_remote_lib::run()
}
