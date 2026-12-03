use serde::Deserialize;
use std::fmt;
use std::io::Write;
use std::net::Ipv4Addr;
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
    respose_status: ResponseStatus,
    pub data_path: DataPath,
    #[serde(default)]
    pub files: Files,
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

impl Brother {
    pub fn new(host: Ipv4Addr) -> Result<Self> {
        if !host.is_private() {
            return Err("Only private IPv4 addresses are supported".into());
        }
        Ok(Self { host })
    }

    pub fn info(&self) -> Result<Info> {
        let data = retry_read(|| self.request_once("/info", None), std::thread::sleep)?;
        parse_info(&data)
    }

    pub fn storage(&self) -> Result<Storage> {
        self.info()?;
        let body = storage_body();
        let data = retry_read(
            || self.request_once("/sewing/sewing.cgi", Some(body.as_bytes())),
            std::thread::sleep,
        )?;
        parse_storage(&data)
    }

    fn request_once(&self, path: &str, body: Option<&[u8]>) -> Result<Vec<u8>> {
        // The machine has a self-signed certificate and legacy RSA TLS.
        // Restrict the exception to this explicit LAN address; do not use proxies.
        let mut cmd = Command::new("curl");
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
            "--ciphers",
            "DEFAULT:@SECLEVEL=1",
            "--connect-timeout",
            "15",
            "--max-time",
            "30",
            "--max-filesize",
            "1048576",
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
        Ok(output.stdout)
    }
}

fn storage_body() -> String {
    format!(
        "--{BOUNDARY}\r\nContent-Disposition:form-data;name=\"req_parameter\";filename=\"req_parameter\"\r\nContent-Type:text/plain\r\n\r\nreq_sessionid=0&req_appid=23&req_appver=120&req_appstate=2\r\n--{BOUNDARY}--\r\n"
    )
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
