//! Private, bounded JSONL sessions for persistent integration companions.

use std::io::{self, BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread;
use std::time::Duration;

use winc_config::Json;

/// Maximum size of one UTF-8 protocol message.
pub const MAX_MESSAGE: usize = 4 << 20;

/// A message or terminal state produced by a companion.
#[derive(Debug)]
pub enum Event {
    /// A successfully parsed protocol object.
    Message(Json),
    /// The process or its transport ended.
    Closed(String),
}

/// An owned companion process. Dropping the session stops its process group.
pub struct Session {
    input: SyncSender<Json>,
    output: Receiver<Event>,
    stopping: Arc<AtomicBool>,
}

impl Session {
    /// Launch a local companion, preserving only common runtime variables and explicit overrides.
    ///
    /// `wake` schedules collection of available events; it must not block on the UI thread.
    ///
    /// # Errors
    /// Returns a process creation error if the companion cannot start.
    pub fn spawn(
        mut command: Command,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let explicit: Vec<_> = command
            .get_envs()
            .map(|(key, value)| (key.to_owned(), value.map(std::ffi::OsStr::to_owned)))
            .collect();
        command.env_clear();
        for name in [
            "PATH",
            "HOME",
            "USERPROFILE",
            "SystemRoot",
            "SYSTEMROOT",
            "WINDIR",
            "TEMP",
            "TMP",
            "TMPDIR",
            "LANG",
            "LC_ALL",
            "LC_CTYPE",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_CACHE_HOME",
            "XDG_RUNTIME_DIR",
            "DBUS_SESSION_BUS_ADDRESS",
            "DISPLAY",
            "WAYLAND_DISPLAY",
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "NO_PROXY",
            "http_proxy",
            "https_proxy",
            "all_proxy",
            "no_proxy",
            "SSL_CERT_FILE",
            "SSL_CERT_DIR",
        ] {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        for (name, value) in explicit {
            if let Some(value) = value {
                command.env(name, value);
            } else {
                command.env_remove(name);
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command.spawn()?;
        let Some(mut stdin) = child.stdin.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::other("Integration input unavailable"));
        };
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::other("Integration output unavailable"));
        };
        let stopping = Arc::new(AtomicBool::new(false));
        let wake = Arc::new(wake);
        let (input, requests) = mpsc::sync_channel::<Json>(8);
        let (events, output) = mpsc::sync_channel(8);
        let stop = Arc::clone(&stopping);
        thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                match requests.recv_timeout(Duration::from_millis(100)) {
                    Ok(message) => {
                        let bytes = message.compact();
                        if stdin
                            .write_all(bytes.as_bytes())
                            .and_then(|()| stdin.write_all(b"\n"))
                            .and_then(|()| stdin.flush())
                            .is_err()
                        {
                            stop.store(true, Ordering::Release);
                            break;
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });
        let stop = Arc::clone(&stopping);
        let notify = Arc::clone(&wake);
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let event = match read_message(&mut reader) {
                    Ok(Some(message)) => Event::Message(message),
                    Ok(None) => break,
                    Err(_) => {
                        let _ = events.send(Event::Closed("Invalid integration message".into()));
                        notify();
                        break;
                    }
                };
                if events.send(event).is_err() {
                    break;
                }
                notify();
            }
            stop.store(true, Ordering::Release);
            let _ = events.send(Event::Closed("Integration stopped".into()));
            notify();
        });
        let stop = Arc::clone(&stopping);
        thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                if child.try_wait().ok().flatten().is_some() {
                    stop.store(true, Ordering::Release);
                    break;
                }
                thread::sleep(Duration::from_millis(100));
            }
            thread::sleep(Duration::from_millis(200));
            #[cfg(unix)]
            {
                let _ = Command::new("/bin/kill")
                    .args(["-TERM", &format!("-{}", child.id())])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                thread::sleep(Duration::from_secs(2));
                let _ = Command::new("/bin/kill")
                    .args(["-KILL", &format!("-{}", child.id())])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
            #[cfg(windows)]
            {
                let _ = Command::new("taskkill")
                    .args(["/PID", &child.id().to_string(), "/T", "/F"])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
            let _ = child.kill();
            let _ = child.wait();
        });
        Ok(Self {
            input,
            output,
            stopping,
        })
    }

    /// Queue a bounded message without waiting for the companion to read it.
    ///
    /// # Errors
    /// Returns an error for oversized messages, a full queue, or a stopped session.
    pub fn send(&self, message: Json) -> io::Result<()> {
        if message.compact().len() > MAX_MESSAGE {
            return Err(io::Error::other("Integration message is too large"));
        }
        if self.stopping.load(Ordering::Acquire) {
            return Err(io::Error::other("Integration is not running"));
        }
        self.input
            .try_send(message)
            .map_err(|_| io::Error::other("Integration is busy or stopped"))
    }

    /// Collect one available event, without blocking.
    pub fn poll(&self) -> Option<Event> {
        self.output.try_recv().ok()
    }

    /// Whether the companion is still running.
    pub fn is_running(&self) -> bool {
        !self.stopping.load(Ordering::Acquire)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
    }
}

fn read_message(reader: &mut impl BufRead) -> io::Result<Option<Json>> {
    let mut bytes = Vec::new();
    let mut limited = std::io::Read::take(reader, (MAX_MESSAGE + 1) as u64);
    let count = limited.read_until(b'\n', &mut bytes)?;
    if count == 0 {
        return Ok(None);
    }
    if count > MAX_MESSAGE || bytes.last() != Some(&b'\n') {
        return Err(io::Error::other(
            "Oversized or incomplete integration message",
        ));
    }
    let text = std::str::from_utf8(&bytes).map_err(io::Error::other)?;
    let message = Json::parse(text)
        .filter(|value| value.as_object().is_some())
        .ok_or_else(|| io::Error::other("Invalid integration JSON"))?;
    Ok(Some(message))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn real_session_round_trips_and_drops_a_stubborn_process_group() {
        let path =
            std::env::temp_dir().join(format!("winc-integration-process-{}", std::process::id()));
        let mut command = Command::new("/bin/sh");
        command.args([
            "-c",
            "echo $$ > \"$WINC_FIXTURE_PID\"; trap '' TERM; cat; sleep 30",
        ]);
        command.env("WINC_FIXTURE_PID", &path);
        let session = Session::spawn(command, || {}).unwrap();
        let value = Json::object([("type", Json::String("fixture".into()))]);
        session.send(value).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(Event::Message(value)) = session.poll() {
                assert_eq!(value.get("type").and_then(Json::as_str), Some("fixture"));
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
        let pid = std::fs::read_to_string(&path).unwrap();
        drop(session);
        loop {
            let alive = Command::new("/bin/kill")
                .args(["-0", pid.trim()])
                .stderr(Stdio::null())
                .status()
                .unwrap()
                .success();
            if !alive {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            thread::sleep(Duration::from_millis(20));
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn framing_rejects_oversized_incomplete_and_non_object_messages() {
        for input in [
            b"[]\n".to_vec(),
            b"{}".to_vec(),
            vec![b' '; MAX_MESSAGE + 1],
        ] {
            assert!(read_message(&mut std::io::Cursor::new(input)).is_err());
        }
        let value = read_message(&mut std::io::Cursor::new(b"{\"type\":\"view\"}\n")).unwrap();
        assert_eq!(
            value.unwrap().get("type").and_then(Json::as_str),
            Some("view")
        );
    }
}
