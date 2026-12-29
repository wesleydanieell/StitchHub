use serde::Deserialize;
use std::fmt;
use std::io::{Read, Write};
use std::net::Ipv4Addr;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const READ_DELAYS: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(2)];
const BOUNDARY: &str = "---------------------------7e11408607e8";

#[derive(Debug)]
struct CurlFailure {
    code: Option<i32>,
    message: String,
}

impl fmt::Display for CurlFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Machine request failed: {}", self.message)
    }
}

impl std::error::Error for CurlFailure {}

fn is_transient(error: &(dyn std::error::Error + 'static)) -> bool {
    error
        .downcast_ref::<CurlFailure>()
        .is_some_and(|failure| matches!(failure.code, Some(7 | 28 | 52 | 55 | 56)))
}

// Only use this for diagnostic requests that do not upload or delete files.
fn retry_read<T>(
    mut attempt: impl FnMut() -> Result<T>,
    mut pause: impl FnMut(Duration),
) -> Result<T> {
    for (index, delay) in READ_DELAYS.into_iter().enumerate() {
        match attempt() {
            Err(error) if is_transient(error.as_ref()) => {
                eprintln!(
                    "Read attempt {} failed: {error}; retrying in {}s",
                    index + 1,
                    delay.as_secs()
                );
                pause(delay);
            }
            result => return result,
        }
    }
    attempt()
}

pub struct Brother {
    host: Ipv4Addr,
}

#[derive(Debug, Deserialize)]
pub struct Info {
    pub model: u32,
    #[serde(rename = "machine-id")]
    pub machine_id: Option<String>,
    pub name: String,
    pub version: String,
    pub apis: Apis,
    pub features: Features,
}

#[derive(Debug, Deserialize)]
pub struct Apis {
    pub pedxml: Api,
}

#[derive(Debug, Deserialize)]
pub struct Api {
    pub version: u32,
}

#[derive(Debug, Deserialize)]
pub struct Features {
    pub embwidth: u32,
    pub embheight: u32,
    pub postsize: u64,
}

#[derive(Debug, Deserialize)]
pub struct Storage {
    term_info: Option<TermInfo>,
    respose_status: ResponseStatus,
    pub data_path: DataPath,
    #[serde(default)]
    pub files: Files,
}

#[derive(Debug, Deserialize)]
struct TermInfo {
    session_id: u32,
}

#[derive(Debug)]
struct Response {
    status: u16,
    body: Vec<u8>,
}

impl Response {
    fn diagnostic_body(&self) -> Result<&[u8]> {
        if self.status != 200 {
            return Err(format!("Unexpected diagnostic HTTP status {}", self.status).into());
        }
        Ok(&self.body)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Delivery {
    Confirmed(String),
    Acknowledged,
    Uncertain,
}

#[derive(Debug, Deserialize)]
struct ResponseStatus {
    error_code: u32,
}

#[derive(Debug, Deserialize)]
pub struct DataPath {
    pub upload_size: u64,
    pub upload_freesize: u64,
}

#[derive(Debug, Default, Deserialize)]
pub struct Files {
    #[serde(default)]
    pub file_name: Vec<String>,
}

// Serialize PEDXML sessions across the desktop and CLI. Diagnostic /info
// requests do not open a PEDXML session and can run independently.
fn session_lock() -> Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.create(true).truncate(false).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    Ok(options.open(crate::data_dir()?.join("machine-session.lock"))?)
}

impl Brother {
    pub fn new(host: Ipv4Addr) -> Result<Self> {
        if !host.is_private() {
            return Err("Only private IPv4 addresses are supported".into());
        }
        Ok(Self { host })
    }

    pub fn info(&self) -> Result<Info> {
        let data = retry_read(|| self.request_once("/info", None), std::thread::sleep)?;
        parse_info(data.diagnostic_body()?)
    }

    pub(crate) fn probe(&self) -> Result<Info> {
        let response = self.request("/info", None, "3", "6")?;
        parse_info(response.diagnostic_body()?)
    }

    pub fn storage(&self) -> Result<Storage> {
        let lock = session_lock()?;
        lock.lock()?;
        self.info()?;
        self.read_storage()
    }

    pub(crate) fn probe_storage(&self, id: &str) -> Result<Option<DataPath>> {
        let lock = session_lock()?;
        if lock.try_lock().is_err() {
            return Ok(None);
        }
        let info = self.probe()?;
        if info.machine_id.as_deref() != Some(id) {
            return Err("Machine identity changed".into());
        }
        let body = storage_body();
        let response = self.request("/sewing/sewing.cgi", Some(body.as_bytes()), "3", "6")?;
        Ok(Some(parse_storage(response.diagnostic_body()?)?.data_path))
    }

    fn read_storage(&self) -> Result<Storage> {
        let body = storage_body();
        let data = retry_read(
            || self.request_once("/sewing/sewing.cgi", Some(body.as_bytes())),
            std::thread::sleep,
        )?;
        parse_storage(data.diagnostic_body()?)
    }

    pub fn send(
        &self,
        machine_id: &str,
        name: &str,
        pes: &[u8],
        allow_rotation: bool,
    ) -> Result<Delivery> {
        let lock = session_lock()?;
        lock.lock()?;
        let (width, height) = checked_pes_dimensions(pes)?;
        let info = self.info()?;
        if info.machine_id.as_deref() != Some(machine_id) {
            return Err("Machine identity changed; verify the address before sending".into());
        }
        check_transfer_area(width, height, &info.features, allow_rotation)?;
        let before = self.read_storage()?;
        let session = before
            .term_info
            .as_ref()
            .ok_or("Machine did not return a session ID")?
            .session_id;
        let body = upload_body(session, name, pes)?;
        if body.len() as u64 > info.features.postsize
            || pes.len() as u64 > before.data_path.upload_freesize
        {
            return Err("Insufficient machine storage or POST capacity".into());
        }
        eprintln!(
            "Sending {name} ({} bytes) once; do not retry until delivery is verified",
            pes.len()
        );
        let acknowledged = match self.request_once("/sewing/sewing.cgi", Some(&body)) {
            Ok(response) if response.status == 204 => true,
            Ok(response) => {
                eprintln!("Unexpected upload HTTP status {}", response.status);
                false
            }
            Err(error) => {
                eprintln!("Upload result unknown: {error}");
                false
            }
        };
        // Never retry the upload, including when the acknowledgement is lost.
        match self.read_storage() {
            Ok(after) => {
                if let Some(name) = received_file(&before, &after, pes.len() as u64) {
                    eprintln!("Storage evidence: new file {name}, expected byte count");
                    if acknowledged {
                        return Ok(Delivery::Confirmed(name));
                    }
                }
            }
            Err(error) => eprintln!("Cannot verify storage: {error}"),
        }
        Ok(if acknowledged {
            Delivery::Acknowledged
        } else {
            Delivery::Uncertain
        })
    }

    fn request_once(&self, path: &str, body: Option<&[u8]>) -> Result<Response> {
        self.request(path, body, "15", "30")
    }

    fn request(
        &self,
        path: &str,
        body: Option<&[u8]>,
        connect: &str,
        total: &str,
    ) -> Result<Response> {
        // The machine has a self-signed certificate and legacy RSA TLS.
        // Restrict the exception to this explicit LAN address; do not use proxies.
        let mut cmd = Command::new("curl");
        // Prevent accidental TLS session key logging through inherited settings.
        cmd.env_remove("SSLKEYLOGFILE");
        cmd.args([
            "--disable",
            "--silent",
            "--show-error",
            "--fail",
            "--noproxy",
            "*",
            "--proto",
            "=https",
            "--insecure",
            "--tlsv1.2",
            "--tls-max",
            "1.2",
        ]);
        // Windows Schannel and Apple's curl do not accept OpenSSL cipher strings.
        #[cfg(all(unix, not(target_os = "macos")))]
        cmd.args(["--ciphers", "DEFAULT:@SECLEVEL=1"]);
        cmd.args([
            "--connect-timeout",
            connect,
            "--max-time",
            total,
            "--max-filesize",
            "1048576",
            "--write-out",
            "%{http_code}",
        ]);
        if body.is_some() {
            cmd.args([
                "--header",
                &format!("Content-Type: multipart/form-data;boundary={BOUNDARY}"),
                "--data-binary",
                "@-",
            ])
            .stdin(Stdio::piped());
        } else {
            cmd.stdin(Stdio::null());
        }
        let mut child = cmd
            .arg(format!("https://{}{path}", self.host))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let write = if let Some(body) = body {
            child.stdin.take().expect("piped stdin").write_all(body)
        } else {
            Ok(())
        };
        let output = child.wait_with_output()?;
        if !output.status.success() {
            return Err(CurlFailure {
                code: output.status.code(),
                message: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            }
            .into());
        }
        write?;
        let mut bytes = output.stdout;
        let status_at = bytes.len().checked_sub(3).ok_or("Missing HTTP status")?;
        let status = std::str::from_utf8(&bytes[status_at..])?.parse()?;
        if status_at > 1_048_576 {
            return Err("Machine response exceeds the client size limit".into());
        }
        bytes.truncate(status_at);
        Ok(Response {
            status,
            body: bytes,
        })
    }
}

pub(crate) fn read_pes(path: &Path) -> Result<(String, Vec<u8>)> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Invalid PES filename")?;
    validate_pes_filename(name)?;
    let mut pes = Vec::new();
    std::fs::File::open(path)?
        .take(3_000_001)
        .read_to_end(&mut pes)?;
    if pes.len() > 3_000_000 {
        return Err("PES exceeds the initial client size limit".into());
    }
    pes_dimensions(&pes)?;
    Ok((name.to_owned(), pes))
}

fn validate_pes_filename(name: &str) -> Result<()> {
    if !name.to_ascii_lowercase().ends_with(".pes")
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" ._-".contains(&b))
    {
        return Err("Use a PES filename containing only ASCII letters, digits, spaces, dots, hyphens or underscores".into());
    }
    Ok(())
}

fn parameter_part(session: u32, state: u8) -> String {
    format!(
        "--{BOUNDARY}\r\nContent-Disposition:form-data;name=\"req_parameter\";filename=\"req_parameter\"\r\nContent-Type:text/plain\r\n\r\nreq_sessionid={session}&req_appid=23&req_appver=120&req_appstate={state}\r\n"
    )
}

fn storage_body() -> String {
    format!("{}--{BOUNDARY}--\r\n", parameter_part(0, 2))
}

fn upload_body(session: u32, name: &str, pes: &[u8]) -> Result<Vec<u8>> {
    validate_pes_filename(name)?;
    if pes
        .windows(BOUNDARY.len())
        .any(|bytes| bytes == BOUNDARY.as_bytes())
    {
        return Err("PES contains the fixed multipart boundary".into());
    }
    let mut body = format!("{}--{BOUNDARY}\r\nContent-Disposition:form-data;name=\"myfile\";filename=\"{name}\"\r\nContent-Type:application/octet-stream\r\n\r\n", parameter_part(session, 3)).into_bytes();
    body.extend_from_slice(pes);
    body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
    Ok(body)
}

fn check_transfer_area(
    width: u32,
    height: u32,
    features: &Features,
    allow_rotation: bool,
) -> Result<()> {
    use crate::hoops::{Fit, Hoop};
    let area = Hoop {
        width: features.embwidth,
        height: features.embheight,
    };
    match area.fit(width, height) {
        Fit::Fits => Ok(()),
        Fit::Rotated if allow_rotation => Ok(()),
        Fit::Rotated => Err("Design requires rotation; explicit confirmation is required".into()),
        Fit::TooLarge => Err("Design dimensions exceed the machine embroidery area".into()),
    }
}

pub(crate) fn checked_pes_dimensions(pes: &[u8]) -> Result<(u32, u32)> {
    pes_dimensions(pes)?;
    let design = crate::pec::decode(pes)?;
    Ok(design.checked_dimensions())
}

// Minimal PES/PEC header validation, not a complete stitch decoder.
fn pes_dimensions(pes: &[u8]) -> Result<(u16, u16)> {
    if pes.len() < 12 || !pes.starts_with(b"#PES") || !pes[4..8].iter().all(u8::is_ascii_digit) {
        return Err("Invalid PES header".into());
    }
    let offset = u32::from_le_bytes(pes[8..12].try_into()?) as usize;
    let pec = pes
        .get(offset..)
        .filter(|p| offset >= 12 && p.len() >= 524 && p.starts_with(b"LA:"))
        .ok_or("Invalid PEC block")?;
    let width = u16::from_le_bytes(pec[520..522].try_into()?);
    let height = u16::from_le_bytes(pec[522..524].try_into()?);
    if width == 0 || height == 0 {
        return Err("Empty design dimensions".into());
    }
    Ok((width, height))
}

fn received_file(before: &Storage, after: &Storage, size: u64) -> Option<String> {
    if before.data_path.upload_size != after.data_path.upload_size
        || before.data_path.upload_freesize.checked_sub(size)? != after.data_path.upload_freesize
        || after.files.file_name.len() != before.files.file_name.len() + 1
        || !before
            .files
            .file_name
            .iter()
            .all(|name| after.files.file_name.contains(name))
    {
        return None;
    }
    after
        .files
        .file_name
        .iter()
        .find(|name| !before.files.file_name.contains(name))
        .cloned()
}

fn parse_info(data: &[u8]) -> Result<Info> {
    let info: Info = serde_json::from_slice(data)?;
    if info.apis.pedxml.version != 1 {
        return Err("Unsupported pedxml version".into());
    }
    Ok(info)
}

fn parse_storage(data: &[u8]) -> Result<Storage> {
    let storage: Storage = quick_xml::de::from_reader(data)?;
    if storage.respose_status.error_code != 0 {
        return Err(format!("Machine error {}", storage.respose_status.error_code).into());
    }
    if storage.data_path.upload_freesize > storage.data_path.upload_size {
        return Err("Invalid storage capacity".into());
    }
    Ok(storage)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure(code: i32) -> Box<dyn std::error::Error> {
        CurlFailure {
            code: Some(code),
            message: "simulated failure".into(),
        }
        .into()
    }

    #[test]
    fn retry_recovers_after_two_timeouts() {
        let mut attempts = 0;
        let mut delays = Vec::new();
        let result = retry_read(
            || {
                attempts += 1;
                if attempts < 3 {
                    Err(failure(28))
                } else {
                    Ok(42)
                }
            },
            |delay| delays.push(delay),
        )
        .unwrap();
        assert_eq!(result, 42);
        assert_eq!(attempts, 3);
        assert_eq!(delays, READ_DELAYS);
    }

    #[test]
    fn retry_stops_after_three_failures() {
        let mut attempts = 0;
        let result: Result<()> = retry_read(
            || {
                attempts += 1;
                Err(failure(7))
            },
            |_| {},
        );
        assert!(result.is_err());
        assert_eq!(attempts, 3);
    }

    #[test]
    fn retry_does_not_repeat_permanent_errors() {
        for code in [22, 35, 60, 63] {
            let mut attempts = 0;
            let result: Result<()> = retry_read(
                || {
                    attempts += 1;
                    Err(failure(code))
                },
                |_| panic!("permanent errors must not retry"),
            );
            assert!(result.is_err());
            assert_eq!(attempts, 1);
        }
    }

    #[test]
    fn retry_does_not_repeat_success() {
        assert_eq!(
            retry_read(|| Ok(42), |_| panic!("unexpected retry")).unwrap(),
            42
        );
    }

    #[test]
    fn validates_pes_header_and_dimensions() {
        let mut pes = vec![0; 12 + 524];
        pes[..8].copy_from_slice(b"#PES0001");
        pes[8..12].copy_from_slice(&12u32.to_le_bytes());
        pes[12..15].copy_from_slice(b"LA:");
        pes[532..534].copy_from_slice(&490u16.to_le_bytes());
        pes[534..536].copy_from_slice(&486u16.to_le_bytes());
        assert_eq!(pes_dimensions(&pes).unwrap(), (490, 486));
        assert!(pes_dimensions(&pes[..535]).is_err());
        pes[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(pes_dimensions(&pes).is_err());
    }

    #[test]
    fn live_transfer_area_requires_rotation_consent() {
        let features = Features {
            embwidth: 1600,
            embheight: 2600,
            postsize: 1000,
        };
        assert!(check_transfer_area(1600, 2600, &features, false).is_ok());
        assert!(check_transfer_area(2600, 1600, &features, false).is_err());
        assert!(check_transfer_area(2600, 1600, &features, true).is_ok());
        assert!(check_transfer_area(2601, 1600, &features, false).is_err());
        assert!(check_transfer_area(2601, 1600, &features, true).is_err());
    }

    #[test]
    fn upload_body_preserves_binary_and_session() {
        let pes = b"\x00\xff\r\n";
        let body = upload_body(7, "test.pes", pes).unwrap();
        let prefix = format!(
            "{}--{BOUNDARY}\r\nContent-Disposition:form-data;name=\"myfile\";filename=\"test.pes\"\r\nContent-Type:application/octet-stream\r\n\r\n",
            parameter_part(7, 3)
        );
        assert!(body.starts_with(prefix.as_bytes()));
        assert_eq!(&body[prefix.len()..prefix.len() + pes.len()], pes);
        assert!(body.ends_with(format!("\r\n--{BOUNDARY}--\r\n").as_bytes()));
        assert!(upload_body(0, "test.pes", BOUNDARY.as_bytes()).is_err());
    }

    #[test]
    fn multipart_rejects_invalid_queued_filenames() {
        for name in ["bad\r\nheader.pes", "bad\".pes", "../test.pes", "test.dst"] {
            assert!(upload_body(7, name, b"test").is_err());
        }
        assert!(upload_body(7, "example.PES", b"test").is_ok());
    }

    #[test]
    fn diagnostic_requires_http_200() {
        for status in [204, 301, 302, 404, 500] {
            let response = Response {
                status,
                body: b"valid-looking body".to_vec(),
            };
            assert!(response.diagnostic_body().is_err());
        }
        let response = Response {
            status: 200,
            body: b"body".to_vec(),
        };
        assert_eq!(response.diagnostic_body().unwrap(), b"body");
    }

    #[test]
    fn verification_requires_exact_delta_and_one_new_file() {
        fn storage(free: u64, names: &[&str]) -> Storage {
            Storage {
                term_info: Some(TermInfo { session_id: 0 }),
                respose_status: ResponseStatus { error_code: 0 },
                data_path: DataPath {
                    upload_size: 1000,
                    upload_freesize: free,
                },
                files: Files {
                    file_name: names.iter().map(|s| s.to_string()).collect(),
                },
            }
        }
        let before = storage(900, &["40001.PES"]);
        assert_eq!(
            received_file(&before, &storage(850, &["40001.PES", "40002.PES"]), 50).as_deref(),
            Some("40002.PES")
        );
        assert!(received_file(&before, &storage(851, &["40001.PES", "40002.PES"]), 50).is_none());
        assert!(received_file(&before, &storage(850, &["40002.PES", "40003.PES"]), 50).is_none());
        assert!(received_file(&before, &before, 50).is_none());
    }

    #[test]
    fn rejects_public_addresses() {
        assert!(Brother::new("203.0.113.8".parse().unwrap()).is_err());
        assert!(Brother::new("10.42.1.50".parse().unwrap()).is_ok());
    }

    #[test]
    fn parses_identity() {
        let info = parse_info(br#"{"model":58,"name":"test","version":"1.72","apis":{"pedxml":{"version":1}},"features":{"embwidth":1300,"embheight":1800,"postsize":3000000}}"#).unwrap();
        assert_eq!(info.features.embwidth, 1300);
        assert_eq!(info.model, 58);
    }

    #[test]
    fn rejects_unrelated_identity() {
        assert!(parse_info(br#"{"name":"router"}"#).is_err());
    }

    #[test]
    fn storage_request_has_required_mime_type() {
        let body = storage_body();
        assert!(body.starts_with(&format!("--{BOUNDARY}\r\n")));
        assert!(body.contains("Content-Type:text/plain\r\n\r\nreq_sessionid=0&req_appid=23&req_appver=120&req_appstate=2\r\n"));
        assert!(body.ends_with(&format!("--{BOUNDARY}--\r\n")));
    }

    #[test]
    fn parses_storage_and_files() {
        let storage = parse_storage(br#"<respose_info><respose_status><error_code>0</error_code></respose_status><data_path><upload_size>4194304</upload_size><upload_freesize>4000000</upload_freesize></data_path><files><file_name>40001.PES</file_name><file_name>40002.PES</file_name></files></respose_info>"#).unwrap();
        assert_eq!(storage.data_path.upload_freesize, 4000000);
        assert_eq!(storage.files.file_name.len(), 2);
    }

    #[test]
    fn rejects_failed_storage_response() {
        assert!(parse_storage(br#"<respose_info><respose_status><error_code>1</error_code></respose_status><data_path><upload_size>4</upload_size><upload_freesize>3</upload_freesize></data_path></respose_info>"#).is_err());
    }
}
