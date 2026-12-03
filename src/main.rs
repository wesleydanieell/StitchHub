mod brother;
mod discovery;

use brother::{Brother, Delivery};
use std::path::Path;
use std::process::ExitCode;

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [command, host, rest @ ..] = args.as_slice() else {
        return Err("Usage: stitchhub <info|status|send> <private IPv4 address> [file.pes] | discover <private network/24>".into());
    };
    if command == "discover" && rest.is_empty() {
        let machines = discovery::discover(host)?;
        if machines.is_empty() {
            println!("No compatible machines found; try again or use the machine's IP.");
        }
        for (ip, info) in machines {
            println!(
                "{ip}: {} (model {}, firmware {})",
                info.name, info.model, info.version
            );
        }
        return Ok(());
    }
    let machine = Brother::new(host.parse()?)?;
    match (command.as_str(), rest) {
        ("info", []) => {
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
        ("status", []) => {
            let status = machine.storage()?;
            println!(
                "Storage: {} / {} bytes free",
                status.data_path.upload_freesize, status.data_path.upload_size
            );
            for file in status.files.file_name {
                println!("{file}");
            }
        }
        ("send", [file]) => match machine.send(Path::new(file))? {
            Delivery::Confirmed(name) => println!("Confirmed: {name}"),
            Delivery::Acknowledged => {
                println!(
                    "Machine acknowledged the upload, but storage verification is incomplete."
                );
                return Err("Check the machine before sending again".into());
            }
            Delivery::Uncertain => {
                return Err("Delivery uncertain; check the machine before sending again".into());
            }
        },
        _ => {
            return Err(
                "Usage: stitchhub <info|status|send> <private IPv4 address> [file.pes] | discover <private network/24>".into(),
            );
        }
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
