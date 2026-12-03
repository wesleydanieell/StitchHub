mod brother;
mod discovery;
mod pec;
mod queue;

use brother::Brother;
use queue::Queue;
use std::path::Path;
use std::process::ExitCode;

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if let [command, file, rest @ ..] = args.as_slice()
        && command == "inspect"
    {
        let design = pec::Design::read(Path::new(file))?;
        println!(
            "{:.1} × {:.1} mm; {} stitches; {} color blocks; {} jumps; {} trims",
            f64::from(design.width) / 10.0,
            f64::from(design.height) / 10.0,
            design.stitches,
            design.colors,
            design.jumps,
            design.trims
        );
        match rest {
            [] => {}
            [output] => {
                use std::io::Write;
                std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(output)?
                    .write_all(design.svg().as_bytes())?;
            }
            _ => {
                return Err("Usage: stitchhub inspect <file.pes|file.pec> [new-preview.svg]".into());
            }
        }
        return Ok(());
    }
    if args.first().is_some_and(|arg| arg == "queue") {
        let queue = Queue::open()?;
        match &args[1..] {
            [command, host, file] if command == "add" => {
                println!("Queued job {}", queue.add(host.parse()?, Path::new(file))?);
            }
            [command] if command == "list" => queue.list()?,
            [command] if command == "run" => queue.run(None)?,
            [command, id, resolution] if command == "resolve" => queue.resolve(id.parse()?, resolution)?,
            _ => return Err("Usage: stitchhub queue add <IP> <file.pes> | list | run | resolve <id> <received|not-received>".into()),
        }
        return Ok(());
    }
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
        ("send", [file]) => {
            let queue = Queue::open()?;
            queue.ensure_clear()?;
            let id = queue.add(host.parse()?, Path::new(file))?;
            queue.run(Some(id))?;
        }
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
