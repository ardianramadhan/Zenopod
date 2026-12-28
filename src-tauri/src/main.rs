// Tanpa jendela konsol di versi rilis.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    zenopod_lib::run()
}
