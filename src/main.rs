use std::error::Error;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn Error>> {
    melkkipdf::run(std::env::args_os().skip(1).map(PathBuf::from).collect())
}
