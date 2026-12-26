//! OBS control over its local WebSocket, and Twitch chat while a stream is running.
use crate::cfg;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Error, ErrorKind, Read, Result, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default, Clone)]
pub struct State {
    pub obs: bool,
    pub(crate) revision: u64,
    pub(crate) channel: String,
    pub(crate) chat_revision: u64,
    pub command_failed: bool,
    pub streaming: bool,
    pub timecode: String,
    pub dropped: u64,
    pub frames: u64,
    pub scene: String,
    pub mic_muted: Option<bool>,
    pub chat_joined: bool,
    pub chat: VecDeque<(String, String)>,
}
pub type Shared = Arc<Mutex<State>>;
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cmd {
    Start,
    Stop,
}

/// A click refers to the command and connection that were actually painted.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Intent {
    cmd: Cmd,
    revision: u64,
}

impl State {
    pub fn intent(&self) -> Option<Intent> {
        self.obs.then_some(Intent {
            cmd: if self.streaming { Cmd::Stop } else { Cmd::Start },
            revision: self.revision,
        })
    }
    fn status(&mut self, active: Option<bool>) {
        let streaming = active.unwrap_or(false);
        if self.obs != active.is_some() || self.streaming != streaming {
            self.revision += 1;
            self.command_failed = false;
            self.clear_chat();
        }
        self.obs = active.is_some();
        self.streaming = streaming;
    }
    fn clear_chat(&mut self) {
        self.chat_revision += 1;
        self.chat_joined = false;
        self.chat.clear();
    }
    pub fn set_channel(&mut self, name: &str) {
        if self.channel != name {
            self.channel = name.into();
            self.clear_chat();
        }
    }
    fn subscription(&self) -> Option<(String, u64)> {
        (self.streaming && !self.channel.is_empty()).then(|| (self.channel.clone(), self.chat_revision))
    }
}

#[derive(Default)]
pub struct Confirmation(Option<(Intent, Instant)>);
impl Confirmation {
    pub fn armed(&mut self, state: &State, now: Instant) -> bool {
        self.0 = self.0.filter(|(i, until)| now < *until && Some(*i) == state.intent());
        self.0.is_some()
    }
    pub fn click(&mut self, shown: Intent, state: &State, now: Instant) -> Option<Intent> {
        if state.intent() != Some(shown) {
            self.0 = None;
            return None;
        }
        if self.armed(state, now) {
            self.0 = None;
            return Some(shown);
        }
        self.0 = Some((shown, now + Duration::from_secs(4)));
        None
    }
}

pub fn spawn(channel_name: String) -> (Shared, Sender<Intent>) {
    let s = Shared::default();
    s.lock().unwrap().set_channel(&channel_name);
    let (tx, rx) = channel();
    let a = s.clone();
    std::thread::spawn(move || loop {
        let _ = obs(&a, &rx);
        a.lock().unwrap().status(None);
        std::thread::sleep(Duration::from_secs(10));
        while rx.try_recv().is_ok() {}
    });
    let b = s.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(2));
        let subscription = b.lock().unwrap().subscription();
        if let Some((name, revision)) = subscription {
            let _ = chat(&name, &b, |s| s.chat_revision == revision);
            let mut x = b.lock().unwrap();
            if x.chat_revision == revision {
                x.chat_joined = false;
            }
        }
    });
    (s, tx)
}

struct Ws(TcpStream, u32);
impl Ws {
    fn open(port: u16) -> Result<Ws> {
        let mut s = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(500))?;
        s.set_read_timeout(Some(Duration::from_secs(5)))?;
        write!(s, "GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: YWNpZHJhaW4tb2JzLWtleQ==\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Protocol: obswebsocket.json\r\n\r\n")?;
        let (mut head, mut b) = (vec![], [0u8]);
        while !head.ends_with(b"\r\n\r\n") {
            s.read_exact(&mut b)?;
            head.push(b[0]);
            if head.len() > 8192 {
                return Err(ErrorKind::InvalidData.into());
            }
        }
        if !head.starts_with(b"HTTP/1.1 101") {
            return Err(ErrorKind::ConnectionRefused.into());
        }
        Ok(Ws(s, cfg::now() as u32))
    }
    fn frame(&mut self, op: u8, d: &[u8]) -> Result<()> {
        let mut f = vec![0x80 | op];
        match d.len() {
            n if n < 126 => f.push(0x80 | n as u8),
            n if n < 65536 => {
                f.push(0x80 | 126);
                f.extend((n as u16).to_be_bytes());
            }
            _ => return Err(ErrorKind::InvalidInput.into()),
        }
        self.1 = self.1.wrapping_mul(1664525).wrapping_add(1013904223);
        let k = self.1.to_le_bytes();
        f.extend(k);
        f.extend(d.iter().enumerate().map(|(i, b)| b ^ k[i % 4]));
        self.0.write_all(&f)
    }
    fn send(&mut self, v: Value) -> Result<()> {
        self.frame(1, v.to_string().as_bytes())
    }
    fn recv(&mut self) -> Result<Value> {
        let mut msg = vec![];
        loop {
            let mut h = [0u8; 2];
            self.0.read_exact(&mut h)?;
            let mut n = (h[1] & 127) as u64;
            if n == 126 {
                let mut b = [0; 2];
                self.0.read_exact(&mut b)?;
                n = u16::from_be_bytes(b) as u64;
            } else if n == 127 {
                let mut b = [0; 8];
                self.0.read_exact(&mut b)?;
                n = u64::from_be_bytes(b);
            }
            if n > 4 << 20 {
                return Err(ErrorKind::InvalidData.into());
            }
            let mut d = vec![0; n as usize];
            self.0.read_exact(&mut d)?;
            match h[0] & 15 {
                8 => return Err(ErrorKind::ConnectionAborted.into()),
                9 => self.frame(10, &d)?,
                10 => {}
                _ => {
                    msg.extend(d);
                    if h[0] & 128 != 0 {
                        return serde_json::from_slice(&msg).map_err(Error::from);
                    }
                }
            }
        }
    }
    fn ask(&mut self, kind: &str, data: Value) -> Result<Value> {
        self.send(json!({"op": 6, "d": {"requestType": kind, "requestId": kind, "requestData": data}}))?;
        loop {
            let v = self.recv()?;
            if v["op"] == 7 && v["d"]["requestId"] == kind {
                if v["d"]["requestStatus"]["result"] != true {
                    return Err(Error::other(format!("OBS rejected {kind}")));
                }
                return Ok(v["d"]["responseData"].clone());
            }
        }
    }
}

fn hash(s: String) -> String {
    B64.encode(Sha256::digest(s.as_bytes()))
}
/// OBS's own WebSocket settings, read when connecting and sent nowhere but OBS on this PC.
fn login() -> Result<Ws> {
    let file = std::path::PathBuf::from(std::env::var("APPDATA").unwrap_or_default()).join("obs-studio/plugin_config/obs-websocket/config.json");
    let c: Value = serde_json::from_slice(&std::fs::read(file)?)?;
    let mut ws = Ws::open(c["server_port"].as_u64().unwrap_or(4455) as u16)?;
    let hello = ws.recv()?;
    let mut d = json!({"rpcVersion": 1, "eventSubscriptions": 0});
    let a = &hello["d"]["authentication"];
    if let (Some(ch), Some(salt)) = (a["challenge"].as_str(), a["salt"].as_str()) {
        let pw = c["server_password"].as_str().unwrap_or("");
        d["authentication"] = hash(hash(format!("{pw}{salt}")) + ch).into();
    }
    ws.send(json!({"op": 1, "d": d}))?;
    if ws.recv()?["op"] != 2 {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok(ws)
}
fn read(ws: &mut Ws, s: &Shared) -> Result<()> {
    let st = ws.ask("GetStreamStatus", json!({}))?;
    let scene = ws.ask("GetCurrentProgramScene", json!({}))?;
    let mic = ws.ask("GetSpecialInputs", json!({}))?["mic1"].as_str().map(String::from);
    let muted = match mic {
        Some(m) => ws.ask("GetInputMute", json!({"inputName": m}))?["inputMuted"].as_bool(),
        None => None,
    };
    let mut x = s.lock().unwrap();
    x.status(Some(st["outputActive"].as_bool().ok_or(ErrorKind::InvalidData)?));
    x.timecode = st["outputTimecode"].as_str().unwrap_or("").split('.').next().unwrap_or("").into();
    x.dropped = st["outputSkippedFrames"].as_u64().unwrap_or(0);
    x.frames = st["outputTotalFrames"].as_u64().unwrap_or(0);
    x.scene = scene["currentProgramSceneName"].as_str().unwrap_or("").into();
    x.mic_muted = muted;
    Ok(())
}
fn obs(s: &Shared, rx: &Receiver<Intent>) -> Result<()> {
    let mut ws = login()?;
    loop {
        read(&mut ws, s)?;
        match rx.recv_timeout(Duration::from_secs(3)) {
            Ok(c) => {
                // Revalidate immediately before sending. A stale Stop must never
                // turn into a Start, even across a reconnect or an external stop.
                read(&mut ws, s)?;
                if s.lock().unwrap().intent() == Some(c) {
                    let result = ws.ask(if c.cmd == Cmd::Start { "StartStream" } else { "StopStream" }, json!({}));
                    s.lock().unwrap().command_failed = result.is_err();
                    if let Err(e) = result {
                        cfg::report(e);
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(_) => return Ok(()),
        }
    }
}

/// Anonymous, read-only chat. Leaves when `stay` says so.
fn chat(name: &str, s: &Shared, stay: impl Fn(&State) -> bool) -> Result<()> {
    if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(ErrorKind::InvalidInput.into());
    }
    let addr = "irc.chat.twitch.tv:6667".to_socket_addrs()?.next().ok_or(ErrorKind::NotFound)?;
    let mut t = TcpStream::connect_timeout(&addr, Duration::from_secs(5))?;
    t.set_read_timeout(Some(Duration::from_secs(1)))?;
    if !stay(&s.lock().unwrap()) {
        return Ok(());
    }
    write!(t, "NICK justinfan{}\r\nJOIN #{}\r\n", 10000 + cfg::now() as u32 % 80000, name.to_lowercase())?;
    let mut r = BufReader::new(t.try_clone()?);
    let mut buf = vec![];
    while stay(&s.lock().unwrap()) {
        match r.read_until(b'\n', &mut buf) {
            Ok(0) => return Ok(()),
            Ok(_) => {}
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => continue, // keeps a partial line
            Err(e) => return Err(e),
        }
        let line = String::from_utf8_lossy(&buf).trim_end().to_string();
        buf.clear();
        if let Some(x) = line.strip_prefix("PING") {
            write!(t, "PONG{x}\r\n")?;
            continue;
        }
        let mut x = s.lock().unwrap();
        if !stay(&x) {
            return Ok(());
        }
        if line.contains(" 366 ") {
            x.chat_joined = true;
        } else if let Some(m) = message(&line) {
            x.chat.push_back(m);
            while x.chat.len() > 30 {
                x.chat.pop_front();
            }
        }
    }
    Ok(())
}
fn message(line: &str) -> Option<(String, String)> {
    let (user, rest) = line.strip_prefix(':')?.split_once('!')?;
    let (_, text) = rest.split_once(" PRIVMSG #")?.1.split_once(" :")?;
    let text = text.strip_prefix("\u{1}ACTION ").unwrap_or(text);
    Some((user.into(), text.chars().filter(|c| !c.is_control()).take(300).collect()))
}

/// Read-only connection check. Never starts a stream.
pub fn probe(name: &str) -> String {
    let s = Shared::default();
    let o = login().and_then(|mut w| read(&mut w, &s));
    let t = std::time::Instant::now();
    let c = if name.is_empty() { Ok(()) } else { chat(name, &s, |s| !s.chat_joined && t.elapsed() < Duration::from_secs(8)) };
    let x = s.lock().unwrap();
    format!("obs: {o:?} streaming={} mic_muted={:?}\nchat: {c:?} joined={}", x.streaming, x.mic_muted, x.chat_joined)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmation_is_bound_to_command_connection_and_deadline() {
        let now = Instant::now();
        for on in [false, true] {
            let mut s = State::default();
            let mut confirm = Confirmation::default();
            s.status(Some(on));
            let i = s.intent().unwrap();
            assert_eq!(confirm.click(i, &s, now), None);
            s.status(Some(!on));
            assert_eq!(confirm.click(i, &s, now), None);
            assert_eq!(confirm.click(s.intent().unwrap(), &s, now), None);
            s.status(None);
            s.status(Some(!on));
            let new = s.intent().unwrap();
            assert_eq!(confirm.click(new, &s, now), None);
            let later = now + Duration::from_secs(4);
            assert_eq!(confirm.click(new, &s, later), None);
            assert_eq!(confirm.click(new, &s, later), Some(new));
            assert!(!confirm.armed(&s, later));
        }
    }
    #[test]
    fn chat_cannot_cross_channels_or_streams() {
        let mut s = State::default();
        s.status(Some(true));
        s.set_channel("a");
        let (_, rev) = s.subscription().unwrap();
        s.chat.push_back(("test".into(), "hello".into()));
        s.chat_joined = true;
        s.set_channel("b");
        assert!(s.chat.is_empty() && !s.chat_joined && s.chat_revision != rev);
        assert_eq!(s.subscription().unwrap().0, "b");
        s.set_channel("");
        assert!(s.subscription().is_none());
        s.set_channel("a");
        s.status(Some(false));
        assert!(s.subscription().is_none());
    }

    #[test]
    fn irc_lines() {
        let m = super::message(":bob!bob@bob.tmi.twitch.tv PRIVMSG #channel :hi: there").unwrap();
        assert_eq!(m, ("bob".into(), "hi: there".into()));
        assert!(super::message(":tmi.twitch.tv 366 a #channel :End").is_none());
    }
    #[test]
    fn obs_auth_matches_the_documented_example() {
        let secret = super::hash("supersecretpassword".to_string() + "lM1GncleQOaCu9lT1yeUZhFYnqhsLLP1G5lAGo3ixaI=");
        assert_eq!(super::hash(secret + "+IxH4CnCiqpX1rM9scsNynZzbOe4KhDeYcTNS3PDaeY="), "1Ct943GAT+6YQUUX47Ia/ncufilbe6+oD6lY+5kaCu4=");
    }
}
