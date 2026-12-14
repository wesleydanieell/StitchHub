mod brother;
mod design_builder;
mod devices;
mod discovery;
mod dst;
mod exp;
mod file_ops;
mod hoops;
mod jef;
mod library;
mod palette_edit;
mod pec;
mod pes_colors;
mod pes_writer;
mod planning;
mod platform;
mod queue;
mod step_export;
mod stitch_steps;
mod timing;
mod ui;
mod vp3;

use brother::Brother;
use queue::Queue;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn data_dir() -> Result<PathBuf, Box<dyn std::error::Error>> {
    #[cfg(unix)]
    let root = std::env::var_os("XDG_DATA_HOME")
        .filter(|path| Path::new(path).is_absolute())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")));
    #[cfg(windows)]
    let root = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let root = root
        .ok_or("No application data directory")?
        .join("stitchhub");
    ensure_private_data_dir(&root)?;
    Ok(root)
}

fn ensure_private_data_dir(root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    builder.mode(0o700);
    builder.create(root)?;
    let metadata = std::fs::symlink_metadata(root)?;
    #[cfg(unix)]
    let restricted = metadata.permissions().mode() & 0o077 == 0;
    #[cfg(windows)]
    let restricted = {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
    };
    if !metadata.is_dir() || !restricted {
        return Err(
            "StitchHub requires a private application data directory without symbolic links".into(),
        );
    }
    Ok(())
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "devices") {
        match &args[1..] {
            [cmd] if cmd == "list" => {
                for d in devices::list()? {
                    println!("{}\t{}", d.name, d.host);
                }
            }
            [cmd, host] if cmd == "add" => {
                let d = devices::verify(host.parse()?)?;
                devices::select(&d.id)?;
                println!("Registered {} ({})", d.name, d.host);
            }
            [cmd] if cmd == "discover" => {
                println!("{} compatible machines found", devices::discover_local()?)
            }
            _ => return Err("Usage: stitchhub devices list | add <IP> | discover".into()),
        }
        return Ok(());
    }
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
                return Err(
                    "Usage: stitchhub inspect <file.pes|file.pec|file.dst|file.jef|file.exp|file.vp3> [new-preview.svg]"
                        .into(),
                );
            }
        }
        return Ok(());
    }
    if let [command, source, destination] = args.as_slice()
        && command == "convert"
    {
        pes_writer::convert(Path::new(source), Path::new(destination))?;
        println!(
            "Experimental PES exported and round-trip validated. Physical machine compatibility is not yet verified; inspect colors and commands before use."
        );
        return Ok(());
    }
    if let [command, folder, sources @ ..] = args.as_slice()
        && command == "convert-batch"
    {
        let sources = sources.iter().map(PathBuf::from).collect::<Vec<_>>();
        let rows = pes_writer::convert_batch(&sources, Path::new(folder), |_, _| {})?;
        let mut failed = 0;
        for row in rows {
            match row.outcome {
                Ok(path) => println!("OK\t{}\t{}", row.source.display(), path.display()),
                Err(e) => {
                    failed += 1;
                    eprintln!("ERROR\t{}\t{e}", row.source.display());
                }
            }
        }
        if failed != 0 {
            return Err(format!("{failed} file(s) not exported").into());
        }
        return Ok(());
    }
    if args.first().is_some_and(|arg| arg == "library") {
        let mut library = library::Library::open()?;
        match &args[1..] {
            [command, root] if command == "scan" => {
                let result = library.scan(Path::new(root))?;
                println!(
                    "{} updated, {} unchanged, {} invalid, {} removed",
                    result.updated, result.unchanged, result.invalid, result.removed
                );
                library.compact_legacy_previews()?;
            }
            [command] if command == "list" => library.list("")?,
            [command, query] if command == "search" => library.list(query)?,
            _ => {
                return Err("Usage: stitchhub library scan <folder> | list | search <text>".into());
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
            [command] if command == "history" => {
                for r in queue::history()?{
                    println!("{}\t{}\t{}\t{}\t{}\t{} bytes\t{}\t{}",r.id,r.state,r.host,r.machine_id,r.name,r.bytes,r.received_at.map_or_else(||"unknown date".into(),|t|t.to_string()),r.detail);
                }
            }
            [command] if command == "run" => queue.run(None)?,
            [command, id, resolution] if command == "resolve" => queue.resolve(id.parse()?, resolution)?,
            _ => return Err("Usage: stitchhub queue add <IP> <file.pes> | list | history | run | resolve <id> <received|not-received>".into()),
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
    if std::env::args_os().len() == 1 {
        return ui::run();
    }
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(all(test, unix))]
mod privacy_tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn data_directory_rejects_shared_permissions_and_symlinks() {
        let root =
            std::env::temp_dir().join(format!("stitchhub-data-privacy-{}", std::process::id()));
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&root)
            .unwrap();
        let private = root.join("private");
        ensure_private_data_dir(&private).unwrap();
        assert_eq!(
            std::fs::metadata(&private).unwrap().permissions().mode() & 0o777,
            0o700
        );
        std::fs::set_permissions(&private, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(ensure_private_data_dir(&private).is_err());
        std::fs::set_permissions(&private, std::fs::Permissions::from_mode(0o700)).unwrap();
        let linked = root.join("linked");
        symlink(&private, &linked).unwrap();
        assert!(ensure_private_data_dir(&linked).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
