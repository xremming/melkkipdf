// Windows would otherwise open a console window beside the viewer's own. A
// debug build keeps it, as what the viewer reports has nowhere else to go.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    melkkipdf::run(std::env::args().skip(1).collect())
}
