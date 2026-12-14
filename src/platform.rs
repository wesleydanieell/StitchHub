use std::fs::OpenOptions;
use std::process::Command;

pub(crate) fn private_file() -> OpenOptions {
    #[allow(unused_mut)]
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}

pub(crate) fn curl_command() -> std::io::Result<Command> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let bundled = std::env::current_exe()?.with_file_name("curl.exe");
        let mut command = Command::new(if bundled.is_file() {
            bundled.as_os_str()
        } else {
            std::ffi::OsStr::new("curl.exe")
        });
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        Ok(command)
    }
    #[cfg(unix)]
    Ok(Command::new("curl"))
}

#[cfg(windows)]
pub(crate) fn powershell_command() -> std::io::Result<Command> {
    use std::os::windows::process::CommandExt;
    use std::path::PathBuf;
    let system = std::env::var_os("SystemRoot")
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "Missing SystemRoot"))?;
    let mut command =
        Command::new(PathBuf::from(system).join("System32/WindowsPowerShell/v1.0/powershell.exe"));
    command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    Ok(command)
}
