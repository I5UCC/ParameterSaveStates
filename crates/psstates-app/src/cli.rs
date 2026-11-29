use std::path::PathBuf;

use anyhow::{anyhow, Result};
use psstates_core::paths;
use psstates_service::{migrate_legacy_data, VERSION};

use crate::{desktop, open_store};

pub fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => desktop::run(false),
        Some("--minimized") => desktop::run(true),
        Some("--version" | "-V") => {
            println!("{VERSION}");
            Ok(())
        }
        Some("--help" | "-h") => {
            println!("{}", usage());
            Ok(())
        }
        Some("--data-dir") => {
            println!("{}", open_store()?.root().display());
            Ok(())
        }
        Some("migrate") => migrate(args.get(1).map(PathBuf::from)),
        Some(other) => Err(anyhow!("Unknown argument '{other}'\n\n{}", usage())),
    }
}

fn usage() -> String {
    format!(
        "ParameterSaveStates {VERSION}\n\n\
         USAGE:\n  ParameterSaveStates                 start the app\n  \
         ParameterSaveStates --minimized     start in the tray (used by SteamVR)\n  \
         ParameterSaveStates migrate [DIR]   import data of the old Unity version\n  \
         ParameterSaveStates --data-dir      print the data directory\n  \
         ParameterSaveStates --version"
    )
}

fn migrate(dir: Option<PathBuf>) -> Result<()> {
    let dir = match dir {
        Some(dir) => dir,
        None => paths::legacy_profiles_dir()
            .ok_or_else(|| anyhow!("No legacy data found; pass the 'Profiles' folder"))?,
    };
    let report = migrate_legacy_data(&open_store()?, &dir)?;
    println!("{}", report.summary());
    for w in &report.warnings {
        println!("warning: {w}");
    }
    Ok(())
}
