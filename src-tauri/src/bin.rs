use std::path::Path;

/// Paths this long or longer are refused. Windows' own limit is 260; the margin is for safety.
pub const MAX_PATH_LEN: usize = 240;
/// With no size limit on record for a drive (Windows writes it on first use), only this much
/// is sent: every default limit is far above it.
const UNKNOWN_LIMIT_MAX: u64 = 1 << 30;

/// What a file or folder holds, links not followed.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Measured {
    pub bytes: u64,
    /// The longest full path inside it, in the characters Windows counts.
    pub longest: usize,
}

pub(crate) fn path_len(p: &Path) -> usize {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        p.as_os_str().encode_wide().count()
    }
    #[cfg(not(windows))]
    {
        p.as_os_str().len()
    }
}

pub fn gb(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64)
    } else {
        format!("{} MB", (bytes >> 20).max(1))
    }
}

/// How long reading the bin's index may take before `send` gives up and says so. The first read
#[cfg(windows)]
const INDEX_TIME: std::time::Duration = std::time::Duration::from_secs(45);

/// Sizes already read from a bin's index, by bin folder, then by index file name.
type Known = std::collections::HashMap<
    std::path::PathBuf,
    std::collections::HashMap<std::ffi::OsString, u64>,
>;

/// The size an index file ("$I...") records for its item: bytes 8 to 16, little endian.
fn index_size(file: &Path) -> Option<u64> {
    use std::io::Read;
    let mut b = [0u8; 16];
    std::fs::File::open(file).ok()?.read_exact(&mut b).ok()?;
    Some(u64::from_le_bytes(b[8..16].try_into().ok()?))
}

/// Sum the Windows per-item index records instead of visiting every recycled file.
 fn bin_used(bin: &Path, known: &mut Known, limit: std::time::Duration) -> Result<u64, String> {
    let unreadable = || "Hangar couldn't read how full the Recycle Bin is".to_string();
    let started = std::time::Instant::now();
    let users = match std::fs::read_dir(bin) {
        Ok(d) => d,
        // No bin folder yet: nothing in it.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(_) => return Err(unreadable()),
    };
    // One folder per Windows user; the other users' can't be opened, and don't count here.
    let (mut total, mut seen, mut opened) = (0u64, false, false);
    for user in users.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
        seen = true;
        let Ok(items) = std::fs::read_dir(&user) else {
            continue;
        };
        opened = true;
        let old = known.remove(&user).unwrap_or_default();
        let mut now = std::collections::HashMap::with_capacity(old.len());
        let mut late = false;
        let names: std::collections::HashSet<std::ffi::OsString> =
            items.flatten().map(|e| e.file_name()).collect();
        // "$Iabc" describes the item "$Rabc". Windows can leave the index file behind when the item
        // is gone (580 of them, 94 GB on paper, on C:); those hold nothing.
        let holds = |n: &std::ffi::OsString| {
            n.to_str()
                .and_then(|n| n.strip_prefix("$I"))
                .is_some_and(|rest| names.contains(std::ffi::OsStr::new(&format!("$R{rest}"))))
        };
        for name in names.iter().filter(|n| holds(n)).cloned() {
            if started.elapsed() > limit {
                late = true;
                break;
            }
            // One that can't be read has just left the bin, or is still being written.
            if let Some(size) = old
                .get(&name)
                .copied()
                .or_else(|| index_size(&user.join(&name)))
            {
                total = total.saturating_add(size);
                now.insert(name, size);
            }
        }
        if late {
            // Keep what was read, so the next try gets further.
            now.extend(old);
            known.insert(user, now);
            return Err(format!(
                "reading how full the Recycle Bin is took over {} s",
                limit.as_secs()
            ));
        }
        known.insert(user, now);
    }
    if seen && !opened {
        Err(unreadable())
    } else {
        Ok(total)
    }
}

/// The Recycle Bin of `path`'s drive: Ok(Some(room)) = its size limit (Recycle Bin properties)
/// less what is in it, Ok(None) = no limit on record yet. An error when the bin is turned off
/// for that drive or can't be read.
#[cfg(windows)]
pub(crate) fn room(path: &Path) -> Result<Option<u64>, String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        GetVolumeNameForVolumeMountPointW, GetVolumePathNameW,
    };
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let wide = |s: &std::ffi::OsStr| {
        s.encode_wide()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>()
    };
    let mut root = [0u16; 264];
    if unsafe {
        GetVolumePathNameW(
            wide(path.as_os_str()).as_ptr(),
            root.as_mut_ptr(),
            root.len() as u32,
        )
    } == 0
    {
        return Err("Hangar couldn't tell which drive it is on".into());
    }
    let mut vol = [0u16; 64];
    if unsafe {
        GetVolumeNameForVolumeMountPointW(root.as_ptr(), vol.as_mut_ptr(), vol.len() as u32)
    } == 0
    {
        return Err("its drive has no Recycle Bin".into());
    }
    // The volume name looks like \\?\Volume{guid}\ and the bin's settings are filed under {guid}.
    let vol =
        String::from_utf16_lossy(&vol[..vol.iter().position(|c| *c == 0).unwrap_or(vol.len())]);
    let guid = match (vol.find('{'), vol.find('}')) {
        (Some(a), Some(b)) if b > a => &vol[a..=b],
        _ => return Err("its drive has no Recycle Bin".into()),
    };
    let key = wide(std::ffi::OsStr::new(&format!(
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{guid}"
    )));
    let dword = |name: &str| -> Option<u32> {
        let (mut v, mut size) = (0u32, 4u32);
        let name = wide(std::ffi::OsStr::new(name));
        let r = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                &mut v as *mut u32 as *mut _,
                &mut size,
            )
        };
        (r == 0).then_some(v)
    };
    if dword("NukeOnDelete") == Some(1) {
        return Err("the Recycle Bin is turned off for its drive".into());
    }
    let Some(cap) = dword("MaxCapacity") else {
        return Ok(None);
    };
    static KNOWN: std::sync::Mutex<Option<Known>> = std::sync::Mutex::new(None);
    let root =
        String::from_utf16_lossy(&root[..root.iter().position(|c| *c == 0).unwrap_or(root.len())]);
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let known = known.get_or_insert_with(Default::default);
    let used = bin_used(&Path::new(&root).join("$RECYCLE.BIN"), known, INDEX_TIME)?;
    Ok(Some((cap as u64 * (1 << 20)).saturating_sub(used)))
}

#[cfg(not(windows))]
pub(crate) fn room(_path: &Path) -> Result<Option<u64>, String> {
    Ok(Some(u64::MAX))
}

/// Whether what was measured can go to a bin with this much room (None = no limit on record).
/// The error is the reason, worded to follow "it stays where it is: ".
pub fn fits(m: Measured, room: Option<u64>) -> Result<(), String> {
    if m.longest >= MAX_PATH_LEN {
        return Err(format!("a file path inside it is {} characters long, too long for the Recycle Bin (Windows would delete it for good)", m.longest));
    }
    match room {
        // A tenth to spare: other things land in the bin too.
        Some(r) if m.bytes.saturating_add(m.bytes / 10) > r => Err(format!(
            "it is {} and the Recycle Bin has room for {}",
            gb(m.bytes),
            gb(r)
        )),
        None if m.bytes > UNKNOWN_LIMIT_MAX => Err(format!(
            "it is {} and Hangar couldn't read the Recycle Bin's size limit",
            gb(m.bytes)
        )),
        _ => Ok(()),
    }
}
