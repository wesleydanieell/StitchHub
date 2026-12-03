mod brother;

use brother::Brother;
use std::process::ExitCode;

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [command, host] = args.as_slice() else {
        return Err("Usage: stitchhub <info|status> <private IPv4 address>".into());
    };
    let machine = Brother::new(host.parse()?)?;
    match command.as_str() {
        "info" => {
            let info = machine.info()?;
            println!(
                "{} (model {}, firmware {})",
                info.name, info.model, info.version
            );
            println!(
                "Embroidery area: {:.1} × {:.1} mm",
                f64::from(info.features.embwidth) / 10.0,
                f64::from(info.features.embheight) / 10.0
            );
            println!("Maximum request: {} bytes", info.features.postsize);
        }
        "status" => {
            let status = machine.storage()?;
            println!(
                "Storage: {} / {} bytes free",
                status.data_path.upload_freesize, status.data_path.upload_size
            );
            for file in status.files.file_name {
                println!("{file}");
            }
        }
        _ => return Err("Unknown command; use info or status".into()),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
