use neardesk_protocol::ConnectionTicket;
use serde::{Deserialize, Serialize};
use std::{env, fs, io, path::PathBuf};

#[derive(Serialize, Deserialize)]
pub struct Entry {
    pub alias: String,
    pub fingerprint: String,
    pub timestamp: String,
    #[serde(skip)]
    pub ticket: Option<String>,
}
pub struct History {
    pub entries: Vec<Entry>,
    path: Option<PathBuf>,
}
pub(crate) fn config() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    let home = || env::var_os("HOME").map(PathBuf::from);
    let root = if cfg!(windows) {
        env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        home().map(|p| p.join("Library/Application Support"))
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| home().map(|p| p.join(".config")))
    }?;
    Some(root.join("neardesk/history.json"))
}
impl Default for History {
    fn default() -> Self {
        Self::load(config())
    }
}
impl History {
    fn load(path: Option<PathBuf>) -> Self {
        let entries = path
            .as_ref()
            .and_then(|p| fs::read(p).ok())
            .and_then(|s| serde_json::from_slice(&s).ok())
            .unwrap_or_default();
        Self { entries, path }
    }
    pub fn remember(&mut self, raw: &str) -> io::Result<()> {
        let Ok(ticket) = ConnectionTicket::decode_string(raw) else {
            return Ok(());
        };
        let Ok(id) = iroh::EndpointId::from_bytes(&ticket.endpoint_id) else {
            return Ok(());
        };
        let fingerprint: String = id.to_string().chars().take(12).collect();
        let alias = self
            .entries
            .iter()
            .position(|e| e.fingerprint == fingerprint)
            .map(|i| self.entries.remove(i).alias)
            .unwrap_or_default();
        let now = time::OffsetDateTime::now_utc();
        self.entries.insert(
            0,
            Entry {
                alias,
                fingerprint,
                timestamp: format!("{} {:02}:{:02} UTC", now.date(), now.hour(), now.minute()),
                ticket: Some(raw.into()),
            },
        );
        self.entries.truncate(30);
        self.save()
    }
    pub fn save(&mut self) -> io::Result<()> {
        for e in &mut self.entries {
            if e.alias.contains("ra3:") {
                e.alias.clear();
                return Err(io::Error::other("备注不能包含连接码"));
            }
        }
        let path = self
            .path
            .as_ref()
            .ok_or_else(|| io::Error::other("配置目录不可用"))?;
        fs::create_dir_all(path.parent().unwrap())?;
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&tmp, serde_json::to_vec(&self.entries)?)?;
        fs::rename(tmp, path)
    }
}
#[test]
fn history_keeps_credentials_in_memory_only() {
    let path = env::temp_dir().join(format!("neardesk-{}.json", rand::random::<u64>()));
    let mut h = History::load(Some(path.clone()));
    let id = iroh::SecretKey::generate().public();
    let raw = ConnectionTicket::new(*id.as_bytes(), vec![], vec![], rand::random())
        .encode_string()
        .unwrap();
    h.remember("invalid").unwrap();
    assert!(h.entries.is_empty());
    h.remember(&raw).unwrap();
    h.entries[0].alias = "办公".into();
    h.remember(&raw).unwrap();
    assert_eq!(h.entries.len(), 1);
    assert!(h.entries[0].ticket.as_ref() == Some(&raw));
    let json = fs::read_to_string(&path).unwrap();
    assert!(!json.contains("ra3:") && !json.contains("ticket"));
    let loaded = History::load(Some(path.clone()));
    assert!(loaded.entries[0].ticket.is_none());
    assert_eq!(loaded.entries[0].alias, "办公");
    h.entries[0].alias = "ra3:secret".into();
    assert!(h.save().is_err());
    fs::remove_file(path).unwrap();
}
