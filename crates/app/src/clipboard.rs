//! A low priority QUIC stream, independent of video and input. Only the
//! latest update in each direction survives a slow desktop or network.
use crate::session::SessionTelemetry;
use parking_lot::Mutex;
use std::{sync::Arc, time::Duration};
use tokio::sync::watch;

const LIMIT: usize = 1 << 20;
type Epoch = (u64, u64);
type Update = Option<(Epoch, String)>;
type State = Arc<Mutex<SessionTelemetry>>;

fn valid(s: &str) -> bool {
    !s.is_empty() && s.len() <= LIMIT && !s.contains('\0')
}

#[derive(Default)]
struct Mirror {
    epoch: Option<Epoch>,
    last: Option<String>,
}
impl Mirror {
    fn observe(&mut self, epoch: Epoch, text: String) -> Update {
        let fresh = self.epoch == Some(epoch);
        self.epoch = Some(epoch);
        if self.last.as_ref() == Some(&text) {
            return None;
        }
        self.last = Some(text.clone());
        (fresh && valid(&text)).then_some((epoch, text))
    }
    fn incoming(&self, current: Option<Epoch>, epoch: Epoch, text: &str) -> bool {
        current == Some(epoch) && valid(text) && self.last.as_deref() != Some(text)
    }
}

enum Desktop {
    #[cfg(test)]
    Fake(Arc<Mutex<String>>),
    Native(arboard::Clipboard),
    #[cfg(target_os = "linux")]
    Wayland,
}
impl Desktop {
    fn open() -> Option<Self> {
        #[cfg(target_os = "linux")]
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            return Some(Self::Wayland);
        }
        arboard::Clipboard::new().ok().map(Self::Native)
    }
    fn read(&mut self) -> Option<String> {
        match self {
            #[cfg(test)]
            Self::Fake(text) => Some(text.lock().clone()),
            Self::Native(c) => match c.get_text() {
                Ok(text) => Some(text),
                Err(arboard::Error::ContentNotAvailable) => Some(String::new()),
                Err(_) => None,
            },
            #[cfg(target_os = "linux")]
            Self::Wayland => {
                use std::{
                    io::Read,
                    process::{Command, Stdio},
                };
                let mut child = Command::new("wl-paste")
                    .args(["-n", "-t", "text"])
                    .stderr(Stdio::null())
                    .stdout(Stdio::piped())
                    .spawn()
                    .ok()?;
                let mut bytes = Vec::new();
                let result = child
                    .stdout
                    .take()?
                    .take((LIMIT + 1) as u64)
                    .read_to_end(&mut bytes);
                if bytes.len() > LIMIT {
                    let _ = child.kill();
                }
                let status = child.wait().ok()?;
                result.ok()?;
                if !status.success() {
                    return None;
                }
                String::from_utf8(bytes).ok()
            }
        }
    }
    fn write(&mut self, text: &str) -> bool {
        match self {
            #[cfg(test)]
            Self::Fake(value) => {
                *value.lock() = text.to_owned();
                true
            }
            Self::Native(c) => c.set_text(text.to_owned()).is_ok(),
            #[cfg(target_os = "linux")]
            Self::Wayland => {
                use std::{
                    io::Write,
                    process::{Command, Stdio},
                };
                let Ok(mut child) = Command::new("wl-copy")
                    .args(["-t", "text/plain;charset=utf-8"])
                    .stdin(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn()
                else {
                    return false;
                };
                let sent = child
                    .stdin
                    .take()
                    .is_some_and(|mut w| w.write_all(text.as_bytes()).is_ok());
                child.wait().is_ok_and(|s| s.success()) && sent
            }
        }
    }
}

pub fn start(
    conn: iroh::endpoint::Connection,
    state: State,
    host: bool,
) -> tokio::task::JoinSet<()> {
    let mut tasks = tokio::task::JoinSet::new();
    let (out, mut outgoing) = watch::channel::<Update>(None);
    let (incoming, mut input) = watch::channel::<Update>(None);
    let local = state.clone();
    let _ = std::thread::Builder::new()
        .name("clipboard".into())
        .spawn(move || {
            #[cfg(test)]
            let mut desktop = Some(Some(Desktop::Fake(local.lock().fake.clone())));
            #[cfg(not(test))]
            let mut desktop = None;
            let mut mirror = Mirror::default();
            while !out.is_closed() {
                std::thread::sleep(Duration::from_millis(250));
                if out.is_closed() {
                    break;
                }
                let Some(epoch) = local.lock().sync_epoch() else {
                    mirror = Mirror::default();
                    continue;
                };
                let Some(c) = desktop.get_or_insert_with(Desktop::open) else {
                    return;
                };
                if input.has_changed().unwrap_or(false) {
                    let update = input.borrow_and_update().clone();
                    if let Some((stamp, text)) = update
                        && mirror.incoming(local.lock().sync_epoch(), stamp, &text)
                    {
                        if !out.is_closed() && c.write(&text) {
                            mirror = Mirror {
                                epoch: Some(stamp),
                                last: Some(text),
                            };
                        }
                        continue;
                    }
                }
                if let Some(text) = c.read()
                    && local.lock().sync_epoch() == Some(epoch)
                    && let Some(change) = mirror.observe(epoch, text)
                {
                    out.send_replace(Some(change));
                }
            }
        });
    tasks.spawn(async move {
        let Ok((mut tx, mut rx)) = (if host {
            conn.open_bi().await.map_err(|_| ())
        } else {
            conn.accept_bi().await.map_err(|_| ())
        }) else {
            return;
        };
        let _ = tx.set_priority(-5);
        if host {
            if tx.write_all(&[1]).await.is_err() {
                return;
            }
        } else if rx.read_exact(&mut [0]).await.is_err() {
            return;
        }
        let send = async {
            while outgoing.changed().await.is_ok() {
                let Some(((a, b), text)) = outgoing.borrow_and_update().clone() else {
                    continue;
                };
                if state.lock().sync_epoch() != Some((a, b)) || !valid(&text) {
                    continue;
                }
                let mut buf = a.to_be_bytes().to_vec();
                buf.extend(b.to_be_bytes());
                buf.extend((text.len() as u32).to_be_bytes());
                buf.extend(text.as_bytes());
                if tx.write_all(&buf).await.is_err() {
                    break;
                }
            }
        };
        let recv = async {
            let mut header = [0; 20];
            while rx.read_exact(&mut header).await.is_ok() {
                let epoch = (
                    u64::from_be_bytes(header[..8].try_into().unwrap()),
                    u64::from_be_bytes(header[8..16].try_into().unwrap()),
                );
                let n = u32::from_be_bytes(header[16..].try_into().unwrap()) as usize;
                if n > LIMIT {
                    break;
                }
                let mut bytes = vec![0; n];
                if rx.read_exact(&mut bytes).await.is_err() {
                    break;
                }
                if state.lock().sync_epoch() == Some(epoch)
                    && let Ok(text) = String::from_utf8(bytes)
                    && valid(&text)
                {
                    incoming.send_replace(Some((epoch, text)));
                }
            }
        };
        tokio::select! {_=send=>{},_=recv=>{}}
    });
    tasks
}

#[test]
fn bidirectional_baseline_limit_and_echo() {
    let mut a = Mirror::default();
    let mut b = Mirror::default();
    let e = (1, 1);
    for m in [&mut a, &mut b] {
        assert!(m.observe(e, "secret".into()).is_none());
    }
    for reverse in [false, true] {
        let (src, dst) = if reverse {
            (&mut b, &mut a)
        } else {
            (&mut a, &mut b)
        };
        let (_, s) = src.observe(e, format!("🙂{reverse}")).unwrap();
        assert!(dst.incoming(Some(e), e, &s));
        assert!(!dst.incoming(None, e, &s));
        assert!(!dst.incoming(Some((2, 1)), e, &s));
        *dst = Mirror::default();
        assert!(dst.observe(e, s.clone()).is_none());
        assert!(!dst.incoming(Some(e), e, &s));
    }
    let mut s = "é".repeat(LIMIT / 2);
    assert!(a.observe(e, s.clone()).is_some());
    s.push('a');
    assert!(a.observe(e, s.clone()).is_none());
    assert!(!b.incoming(Some(e), e, &s));
    assert!(a.observe((2, 2), "paused".into()).is_none());
}

#[cfg(all(test, target_os = "linux"))]
#[test]
#[ignore = "run in an isolated Xvfb display only"]
fn isolated_x11_text() {
    assert_eq!(
        std::env::var("NEARDESK_ISOLATED_X11")
            .or_else(|_| std::env::var("RA_ISOLATED_X11"))
            .as_deref(),
        Ok("1")
    );
    let mut c = Desktop::open().unwrap();
    for text in ["初始", "new 🙂"] {
        assert!(c.write(text));
        assert_eq!(c.read().as_deref(), Some(text));
    }
}
