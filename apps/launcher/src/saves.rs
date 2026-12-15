//! Offline save transactions for the supported title and the runtime's single XUser.
//! Never extract a path from an archive. Rebuild all names from checked metadata.
use crate::{
    config::Settings,
    platform::{move_new_file, outside, unique_id},
};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_NO_MORE_FILES, GetLastError, INVALID_HANDLE_VALUE},
    System::Diagnostics::ToolHelp::*,
};

// xuser::XUID in the runtime is the single local account.
const USER: &str = "0009000000000001";
const MAGIC: &[u8] = b"RDNA-SAVE-01";
const LIMIT: usize = 64 << 20;
const FILES: [&str; 4] = ["manifest", "blobs", "0", "1"];

#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub name: String,
    pub label: String,
    pub stamp: u64,
    version: u64,
    files: [Vec<u8>; 4],
}

impl Slot {
    pub fn story(&self) -> bool {
        self.name.starts_with("SARC")
    }
    pub fn size(&self) -> usize {
        self.files.iter().map(Vec::len).sum()
    }
    fn directory(&self) -> String {
        let hash = self.name.bytes().fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
        });
        format!("{}~{hash:016x}", self.name)
    }
    fn read(version: u64, stamp: u64, files: [Vec<u8>; 4]) -> Result<Self> {
        let [manifest, count, data, header] = &files;
        ensure!(
            (1..u64::MAX).contains(&version) && count == &2u32.to_le_bytes(),
            "Invalid version or blob count"
        );
        let mut m = manifest.as_slice();
        let name = std::str::from_utf8(field(&mut m)?)?.to_owned();
        ensure!(
            matches!(name.as_str(), "Player" | "SettingsProfileSettings")
                || (name.len() == 8
                    && name.starts_with("SARC")
                    && name.as_bytes()[4..].iter().all(u8::is_ascii_digit)),
            "Unsupported save container"
        );
        ensure!(
            field(&mut m)? == name.as_bytes()
                && field(&mut m)? == b"Save Game Data"
                && field(&mut m)? == b"Save Game Header"
                && m.is_empty(),
            "Unexpected XGameSave manifest"
        );
        ensure!(
            header.len() == 296
                && header[..4] == 6u32.to_le_bytes()
                && !data.is_empty()
                && header[4..8] == (data.len() as u32).to_le_bytes(),
            "Header or payload length mismatch in {name}"
        );
        let text = header[36..]
            .chunks_exact(2)
            .map(|p| u16::from_le_bytes([p[0], p[1]]))
            .take_while(|v| *v != 0)
            .collect::<Vec<_>>();
        let label = String::from_utf16(&text)?;
        ensure!(
            !label.chars().any(char::is_control) && stamp < 253402300800,
            "Invalid save metadata"
        );
        Ok(Self {
            name,
            label,
            version,
            stamp,
            files,
        })
    }
}

fn take<'a>(s: &mut &'a [u8], len: usize) -> Result<&'a [u8]> {
    let (a, b) = s.split_at_checked(len).context("Truncated save package")?;
    *s = b;
    Ok(a)
}
fn field<'a>(s: &mut &'a [u8]) -> Result<&'a [u8]> {
    let n = u32::from_le_bytes(take(s, 4)?.try_into()?) as usize;
    take(s, n)
}
fn encode(slots: &[Slot], profile_id: [u8; 32]) -> Vec<u8> {
    let mut bytes = MAGIC.to_vec();
    bytes.extend(profile_id);
    for slot in slots {
        bytes.extend(slot.version.to_le_bytes());
        bytes.extend(slot.stamp.to_le_bytes());
        for blob in &slot.files {
            bytes.extend((blob.len() as u32).to_le_bytes());
            bytes.extend(blob);
        }
    }
    bytes.extend(Sha256::digest(&bytes));
    bytes
}
fn decode(bytes: &[u8], profile_id: [u8; 32]) -> Result<Vec<Slot>> {
    ensure!(
        bytes.len() <= LIMIT && bytes.len() > MAGIC.len() + 32 && bytes.starts_with(MAGIC),
        "Choose an RDNA Native save export for this title"
    );
    let (body, hash) = bytes.split_at(bytes.len() - 32);
    ensure!(
        &Sha256::digest(body)[..] == hash,
        "Save package failed its SHA-256 integrity check"
    );
    let mut input = &body[MAGIC.len()..];
    ensure!(
        take(&mut input, 32)? == profile_id,
        "Save belongs to a different title or profile"
    );
    let mut slots = Vec::<Slot>::new();
    while !input.is_empty() {
        ensure!(slots.len() < 100, "Too many containers");
        let version = u64::from_le_bytes(take(&mut input, 8)?.try_into()?);
        let stamp = u64::from_le_bytes(take(&mut input, 8)?.try_into()?);
        let mut files: [Vec<u8>; 4] = Default::default();
        for f in &mut files {
            *f = field(&mut input)?.to_vec();
        }
        let slot = Slot::read(version, stamp, files)?;
        ensure!(!slots.iter().any(|s| s.name == slot.name), "Duplicate slot");
        slots.push(slot);
    }
    ensure!(!slots.is_empty(), "Empty package");
    Ok(slots)
}
fn plain(p: &Path, dir: bool) -> Result<fs::Metadata> {
    let m = fs::symlink_metadata(p)?;
    ensure!(
        m.file_attributes() & 0x400 == 0 && if dir { m.is_dir() } else { m.is_file() },
        "Linked or unexpected save path at {}",
        p.display()
    );
    Ok(m)
}
fn bounded(p: &Path, max: usize) -> Result<Vec<u8>> {
    ensure!(plain(p, false)?.len() <= max as u64, "Oversized save file");
    let mut buf = vec![];
    File::open(p)?.take(max as u64 + 1).read_to_end(&mut buf)?;
    ensure!(buf.len() <= max, "Save changed during read");
    Ok(buf)
}
fn profile(s: &Settings) -> Result<PathBuf> {
    ensure!(
        s.data.is_absolute(),
        "Select an absolute runtime data folder"
    );
    outside(&s.data, &s.project, "Save data")?;
    let mut selected = None;
    if let Some(game) = &s.game {
        let game = if game.is_file() {
            game.parent().context("Missing game folder")?
        } else {
            game
        };
        outside(&s.data, game, "Save data")?;
        let config = game.join("MicrosoftGame.config");
        if config.try_exists()? {
            let xml = fs::read_to_string(config)?;
            if let Some((_, tail)) = xml.split_once("<TitleId>") {
                let id = tail
                    .split_once("</TitleId>")
                    .context("Invalid title manifest")?
                    .0
                    .trim();
                ensure!(
                    id.len() == 8 && id.bytes().all(|b| b.is_ascii_hexdigit()),
                    "Invalid title identifier"
                );
                selected = Some(id.to_ascii_uppercase());
            }
        }
    }
    let mut matches = Vec::new();
    for entry in fs::read_dir(&s.data).context("Create a save in the game first")? {
        let entry = entry?;
        let id = entry.file_name().to_string_lossy().to_string();
        if id.len() != 8
            || !id.bytes().all(|b| b.is_ascii_hexdigit())
            || selected
                .as_ref()
                .is_some_and(|wanted| !id.eq_ignore_ascii_case(wanted))
        {
            continue;
        }
        let user = entry.path().join("saves").join(USER);
        if !user.try_exists()? {
            continue;
        }
        plain(&entry.path(), true)?;
        plain(&entry.path().join("saves"), true)?;
        plain(&user, true)?;
        for service in fs::read_dir(user)? {
            let service = service?;
            let scid = service.file_name().to_string_lossy().to_string();
            if scid.starts_with('.') {
                continue;
            }
            if !service.file_type()?.is_dir() {
                continue;
            }
            plain(&service.path(), true)?;
            ensure!(
                scid == "default"
                    || (scid.len() == 36
                        && scid.bytes().enumerate().all(
                            |(i, b)| if [8, 13, 18, 23].contains(&i) {
                                b == b'-'
                            } else {
                                b.is_ascii_hexdigit()
                            }
                        )),
                "Unrecognized save service folder"
            );
            matches.push(PathBuf::from(&id).join("saves").join(USER).join(scid));
        }
    }
    ensure!(
        matches.len() <= 1,
        "Multiple profiles found. Select the matching game and runtime data folders."
    );
    matches
        .pop()
        .context("No active save profile yet. Create a save in the game and refresh.")
}

pub fn active(s: &Settings) -> Result<PathBuf> {
    Ok(s.data.join(profile(s)?))
}

fn identity(s: &Settings) -> Result<[u8; 32]> {
    Ok(Sha256::digest(
        profile(s)?
            .to_string_lossy()
            .to_ascii_lowercase()
            .as_bytes(),
    )
    .into())
}

pub fn scan(root: &Path) -> Result<Vec<Slot>> {
    let mut slots = vec![];
    if !root.try_exists()? {
        return Ok(slots);
    }
    plain(root, true)?;
    let mut budget = LIMIT - 65536;
    for entry in fs::read_dir(root)? {
        let dir = entry?.path();
        plain(&dir, true)?;
        let mut versions = fs::read_dir(&dir)?;
        let ver = versions.next().context("Empty save folder")??;
        ensure!(
            versions.next().is_none(),
            "Multiple or incomplete save versions in {}. Close the game and check the folder.",
            dir.display()
        );
        let ver = ver.path();
        plain(&ver, true)?;
        let name = ver.file_name().unwrap().to_string_lossy();
        let n = name
            .strip_prefix('v')
            .context("Unexpected save folder")?
            .parse::<u64>()?;
        ensure!(
            name == format!("v{n}") && fs::read_dir(&ver)?.count() == 4,
            "Incomplete or unexpected files in {}",
            ver.display()
        );
        let stamp = plain(&ver.join("0"), false)?
            .modified()?
            .duration_since(UNIX_EPOCH)?
            .as_secs();
        let mut files: [Vec<u8>; 4] = Default::default();
        for (f, key) in files.iter_mut().zip(FILES) {
            *f = bounded(&ver.join(key), budget)?;
            budget -= f.len();
        }
        let slot = Slot::read(n, stamp, files)?;
        ensure!(
            slots.len() < 100 && dir.file_name().unwrap() == slot.directory().as_str(),
            "Container identity mismatch"
        );
        slots.push(slot);
    }
    slots.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(slots)
}

fn new_file(path: &Path, data: &[u8]) -> Result<File> {
    let mut f = OpenOptions::new().create_new(true).write(true).open(path)?;
    f.write_all(data)?;
    f.sync_all()?;
    Ok(f)
}

pub fn open_directory(s: &Settings, path: &Path) -> Result<()> {
    if path == backup_dir(s) {
        destination(s, path)?;
        fs::create_dir_all(path)?;
    }
    crate::platform::open_folder(path)
}

pub fn read_backup(s: &Settings, path: &Path) -> Result<Vec<Slot>> {
    if !path.is_dir() {
        return read_package(s, path);
    }
    // The alpha wrote ordinary XGameSave folders, without an archive checksum.
    let mut root = path.to_owned();
    plain(&root, true)?;
    for part in profile(s)?.iter() {
        root.push(part);
        plain(&root, true)?;
    }
    let slots = scan(&root)?;
    ensure!(!slots.is_empty(), "No complete saves in the legacy backup");
    Ok(slots)
}

pub fn read_package(s: &Settings, path: &Path) -> Result<Vec<Slot>> {
    decode(&bounded(path, LIMIT)?, identity(s)?)
}
pub fn backup_dir(s: &Settings) -> PathBuf {
    s.lab.join("backups")
}

fn destination(s: &Settings, path: &Path) -> Result<()> {
    outside(path, &s.data, "Save export")?;
    outside(path, &s.project, "Save export")?;
    if let Some(game) = &s.game {
        outside(
            path,
            if game.is_file() {
                game.parent().unwrap()
            } else {
                game
            },
            "Save export",
        )?;
    }
    Ok(())
}

pub fn export(s: &Settings, slots: &[Slot], path: &Path) -> Result<()> {
    destination(s, path)?;
    ensure!(
        path.extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("rdnasave"))
            && !path.try_exists()?,
        "Choose a new .rdnasave filename"
    );
    let tmp = path.with_file_name(format!(".{}.tmp", unique_id()));
    let bytes = encode(slots, identity(s)?);
    new_file(&tmp, &bytes)?;
    ensure!(
        read_package(s, &tmp)? == slots,
        "Backup verification failed"
    );
    move_new_file(&tmp, path)
}
pub fn backup(s: &Settings, slots: &[Slot], name: &str) -> Result<PathBuf> {
    let name = name.trim();
    ensure!(
        !name.is_empty()
            && name.len() <= 60
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || " -_".contains(c)),
        "Use letters, numbers, spaces or hyphens for the backup name"
    );
    let dir = backup_dir(s);
    destination(s, &dir)?;
    fs::create_dir_all(&dir)?;
    let target = dir.join(format!("{name}-{}.rdnasave", unique_id()));
    export(s, slots, &target)?;
    Ok(target)
}

pub(crate) fn require_runtime_idle(operation: &str) -> Result<()> {
    // One read-only process snapshot also covers a game left running after launcher exit.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        ensure!(
            snap != INVALID_HANDLE_VALUE,
            "Cannot check running sessions"
        );
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of_val(&e) as u32;
        let mut ok = Process32FirstW(snap, &mut e);
        let mut busy = false;
        while ok != 0 {
            let name = String::from_utf16_lossy(
                &e.szExeFile[..e
                    .szExeFile
                    .iter()
                    .position(|v| *v == 0)
                    .unwrap_or(e.szExeFile.len())],
            )
            .to_ascii_lowercase();
            if matches!(name.as_str(), "rdnanative.exe" | "minixs.exe" | "larp.exe") {
                busy = true;
                break;
            }
            ok = Process32NextW(snap, &mut e);
        }
        let end = GetLastError();
        CloseHandle(snap);
        ensure!(
            !busy && end == ERROR_NO_MORE_FILES,
            "Close all runtime sessions before {operation}"
        );
    }
    Ok(())
}

#[derive(Clone)]
pub enum Change {
    Delete(String),
    Merge(Vec<Slot>),
    Restore(Vec<Slot>),
}
impl Change {
    pub fn description(&self) -> String {
        match self {
            Self::Delete(n) => format!("Delete {n}"),
            Self::Merge(v) => format!("Import and replace matching slots · {}", names(v)),
            Self::Restore(v) => format!(
                "Replace the entire profile, including player and settings, with {}",
                names(v)
            ),
        }
    }
}
fn names(v: &[Slot]) -> String {
    v.iter()
        .map(|s| format!("{} ({})", s.name, s.label))
        .collect::<Vec<_>>()
        .join(", ")
}

fn stage(dir: &Path, slots: &[Slot]) -> Result<()> {
    fs::create_dir(dir)?;
    for slot in slots {
        let folder = dir
            .join(slot.directory())
            .join(format!("v{}", slot.version));
        fs::create_dir_all(&folder)?;
        for (key, bytes) in FILES.iter().zip(&slot.files) {
            new_file(&folder.join(key), bytes)?
                .set_modified(UNIX_EPOCH + Duration::from_secs(slot.stamp))?;
        }
    }
    ensure!(scan(dir)? == slots, "Staged save verification failed");
    Ok(())
}
pub fn apply(s: &Settings, expected: &[Slot], change: Change) -> Result<String> {
    require_runtime_idle("changing saves")?;
    transaction(s, expected, change, || {
        require_runtime_idle("changing saves")
    })
}

fn transaction(
    s: &Settings,
    expected: &[Slot],
    change: Change,
    check: fn() -> Result<()>,
) -> Result<String> {
    let root = active(s)?;
    let parent = root.parent().unwrap();
    fs::create_dir_all(parent)?;
    let _lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .share_mode(0)
        .open(parent.join(".rdna-save.lock"))
        .context("Another save operation is active")?;
    let before = scan(&root)?;
    ensure!(
        before == expected,
        "Save list changed. Refresh and review it again"
    );
    let mut after = before.clone();
    match change {
        Change::Delete(name) => {
            ensure!(
                before.iter().any(|v| v.story() && v.name == name),
                "Only existing story slots may be deleted"
            );
            after.retain(|v| v.name != name);
        }
        Change::Merge(slots) => {
            ensure!(
                slots.iter().all(Slot::story),
                "Import individual story exports here. Use Restore for a complete profile."
            );
            for slot in slots {
                after.retain(|v| v.name != slot.name);
                after.push(slot);
            }
        }
        Change::Restore(slots) => {
            ensure!(
                ["Player", "SettingsProfileSettings"]
                    .iter()
                    .all(|name| slots.iter().any(|s| s.name == *name)),
                "Complete profile required for Restore"
            );
            after = slots;
        }
    }
    after.sort_by(|a, b| a.name.cmp(&b.name));
    let backup = if before.is_empty() {
        None
    } else {
        Some(backup(s, &before, "Before change")?)
    };
    let temp = parent.join(format!(".ready-{}", unique_id()));
    stage(&temp, &after)?;
    let old = parent.join(format!(".previous-{}", unique_id()));
    check()?;
    ensure!(
        scan(&root)? == before,
        "Saves changed during preparation. Refresh first."
    );
    let existed = root.try_exists()?;
    if existed {
        move_new_file(&root, &old)?;
    }
    if let Err(e) = move_new_file(&temp, &root) {
        if existed {
            move_new_file(&old, &root).with_context(|| {
                format!(
                    "Recovery required. Previous data remains at {}",
                    old.display()
                )
            })?;
        }
        return Err(e);
    }
    Ok(backup.map_or_else(
        || "Save imported into empty profile".into(),
        |path| {
            format!(
                "Saves updated · previous profile backed up at {}",
                path.display()
            )
        },
    ))
}

pub fn timestamp(secs: u64) -> String {
    // UTC calendar from the Windows FILETIME epoch.
    use windows_sys::Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        System::Time::FileTimeToSystemTime,
    };
    let ticks = (secs + 11644473600) * 10_000_000;
    let ft = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    unsafe {
        let mut date: SYSTEMTIME = std::mem::zeroed();
        if FileTimeToSystemTime(&ft, &mut date) == 0 {
            return "Unknown time".into();
        }
        format!(
            "{:04}-{:02}-{:02}  {:02}:{:02} UTC",
            date.wYear, date.wMonth, date.wDay, date.wHour, date.wMinute
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn slot(name: &str) -> Slot {
        let mut m = vec![];
        for f in [name, name, "Save Game Data", "Save Game Header"] {
            m.extend((f.len() as u32).to_le_bytes());
            m.extend(f.as_bytes());
        }
        let mut header = vec![0; 296];
        header[0] = 6;
        header[4] = 3;
        header[36] = b'A';
        Slot::read(
            3,
            1700000000,
            [m, 2u32.to_le_bytes().to_vec(), vec![1, 2, 3], header],
        )
        .unwrap()
    }
    fn fixture() -> Settings {
        let lab = std::env::temp_dir().join(format!("rdna-fixture-{}", unique_id()));
        fs::create_dir_all(lab.join("data/ABCDEF01/saves").join(USER).join("default")).unwrap();
        Settings {
            data: lab.join("data"),
            lab,
            game: None,
            project: PathBuf::new(),
            ..Default::default()
        }
    }
    #[test]
    fn rejects_tampered_or_incomplete_packages() {
        let a = slot("SARC0001");
        assert!(decode(&encode(&[a.clone(), a.clone()], [1; 32]), [1; 32]).is_err());
        let mut bytes = encode(std::slice::from_ref(&a), [1; 32]);
        assert_eq!(decode(&bytes, [1; 32]).unwrap(), [a.clone()]);
        assert!(decode(&bytes, [2; 32]).is_err());
        bytes[41] ^= 1;
        assert!(decode(&bytes, [1; 32]).is_err());
        assert!(decode(&bytes[..22], [1; 32]).is_err());
        for i in 0..4 {
            let mut torn = a.clone();
            torn.files[i].pop();
            assert!(decode(&encode(&[torn], [1; 32]), [1; 32]).is_err());
        }
    }
    #[test]
    fn backup_import_restore_and_refuse_stale_deletion() {
        let s = fixture();
        let root = active(&s).unwrap();
        fs::create_dir_all(root.parent().unwrap()).unwrap();
        let source = vec![
            slot("Player"),
            slot("SARC0001"),
            slot("SettingsProfileSettings"),
        ];
        fs::remove_dir(&root).unwrap();
        stage(&root, &source).unwrap();
        assert_eq!(read_backup(&s, &s.data).unwrap(), source);
        assert_eq!(scan(&root).unwrap(), source);
        assert!(transaction(&s, &source, Change::Delete("Player".into()), || Ok(())).is_err());
        assert!(backup(&s, &source, "../bad").is_err());
        assert!(
            transaction(
                &s,
                &source,
                Change::Delete("SARC0001".into()),
                || anyhow::bail!("busy")
            )
            .is_err()
        );
        assert_eq!(scan(&root).unwrap(), source);
        transaction(&s, &source, Change::Delete("SARC0001".into()), || Ok(())).unwrap();
        let removed = scan(&root).unwrap();
        assert_eq!(removed.len(), 2);
        let path = fs::read_dir(backup_dir(&s))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(read_package(&s, &path).unwrap(), source);
        assert!(export(&s, &removed, &path).is_err());
        assert!(transaction(&s, &source, Change::Restore(source.clone()), || Ok(())).is_err());
        transaction(&s, &removed, Change::Merge(vec![slot("SARC0002")]), || {
            Ok(())
        })
        .unwrap();
        let merged = scan(&root).unwrap();
        assert_eq!(merged[1].name, "SARC0002");
        transaction(
            &s,
            &merged,
            Change::Restore(read_package(&s, &path).unwrap()),
            || Ok(()),
        )
        .unwrap();
        assert_eq!(scan(&root).unwrap(), source);
        assert!(s.lab.starts_with(std::env::temp_dir()));
        fs::remove_dir_all(s.lab).unwrap();
    }
    #[test]
    fn read_only_local_layout_if_requested() {
        let Some(data) = std::env::var_os("RDNA_TEST_SAVE_ROOT") else {
            return;
        };
        let s = Settings {
            data: data.into(),
            game: None,
            ..Default::default()
        };
        let snapshot = scan(&active(&s).unwrap()).unwrap();
        assert!(snapshot.iter().any(Slot::story));
        assert_eq!(
            decode(
                &encode(&snapshot, identity(&s).unwrap()),
                identity(&s).unwrap()
            )
            .unwrap(),
            snapshot
        );
    }
}
