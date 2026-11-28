//! Shared Windows Shell registration, conflict detection, JSON handler backup/restore,
//! Preview Pane + InfoTip + Thumbnail Provider registration, and process isolation.

use crate::constants::{
    ALL_EXTENSIONS, APPDATA_DIR_NAME, APP_NAME, BACKUP_FILE_NAME, CLSID_STR, DLL_FILE_NAME,
    EXT_AI, EXT_PDF, EXT_PSB, EXT_PSD, INFOTIP_CLSID_STR, INSTALL_DIR_NAME, PREVIEW_CLSID_STR,
    PREVIEW_HANDLER_IID_STR, QUERY_INFO_IID_STR, THREADING_MODEL, THUMBNAIL_PROVIDER_IID_STR,
};
use crate::error::{MickyError, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RegistrationScope {
    /// Per-user under `HKCU\Software\Classes` (default, no admin required).
    PerUser,
    /// Machine-wide under `HKLM\Software\Classes` (requires Administrator).
    MachineWide,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HandlerBackup {
    /// Map from extension (e.g. `".psd"`) to previous default thumbnail handler CLSID.
    pub handlers: BTreeMap<String, Option<String>>,
    /// Map from extension to previous preview handler CLSID.
    #[serde(default)]
    pub preview_handlers: BTreeMap<String, Option<String>>,
    /// Map from extension to previous InfoTip handler CLSID.
    #[serde(default)]
    pub infotip_handlers: BTreeMap<String, Option<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HandlerConflict {
    pub extension: String,
    pub existing_clsid: String,
    pub handler_name: String,
    pub scope: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegistrationStatus {
    pub installed: bool,
    pub scope: String,
    pub dll_path: Option<String>,
    pub psd_enabled: bool,
    pub psb_enabled: bool,
    pub pdf_enabled: bool,
    pub ai_enabled: bool,
    pub conflicts: Vec<HandlerConflict>,
}

/// Default install directory: `C:\Program Files\MickyView`.
pub fn default_install_dir() -> Result<PathBuf> {
    let pf = std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    Ok(pf.join(INSTALL_DIR_NAME))
}

/// Backup file path: `%APPDATA%\MickyView\backup.json`.
pub fn backup_file_path() -> Result<PathBuf> {
    let appdata = std::env::var_os("APPDATA")
        .ok_or_else(|| MickyError::Registry("APPDATA is not set".to_string()))?;
    Ok(PathBuf::from(appdata)
        .join(APPDATA_DIR_NAME)
        .join(BACKUP_FILE_NAME))
}

pub fn load_backup() -> Result<HandlerBackup> {
    let path = backup_file_path()?;
    if !path.is_file() {
        return Ok(HandlerBackup::default());
    }
    let content = std::fs::read_to_string(&path)?;
    serde_json::from_str(&content)
        .map_err(|e| MickyError::Registry(format!("failed to parse backup.json: {e}")))
}

pub fn save_backup(backup: &HandlerBackup) -> Result<()> {
    let path = backup_file_path()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(backup)
        .map_err(|e| MickyError::Registry(format!("failed to serialize backup.json: {e}")))?;
    std::fs::write(&path, json)?;
    Ok(())
}

#[cfg(windows)]
mod win_reg {
    use super::*;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW,
        RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER,
        HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
        REG_VALUE_TYPE,
    };
    use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn root_hkey(scope: RegistrationScope) -> HKEY {
        match scope {
            RegistrationScope::PerUser => HKEY_CURRENT_USER,
            RegistrationScope::MachineWide => HKEY_LOCAL_MACHINE,
        }
    }

    fn classes_subkey(rel: &str) -> String {
        format!("Software\\Classes\\{rel}")
    }

    fn clsid_subkey(clsid: &str) -> String {
        classes_subkey(&format!("CLSID\\{clsid}"))
    }

    fn inproc_subkey(clsid: &str) -> String {
        classes_subkey(&format!("CLSID\\{clsid}\\InprocServer32"))
    }

    fn ext_shellex_subkey(ext: &str, iid: &str) -> String {
        classes_subkey(&format!("{ext}\\ShellEx\\{iid}"))
    }

    fn preview_handlers_list_subkey() -> &'static str {
        "Software\\Microsoft\\Windows\\CurrentVersion\\PreviewHandlers"
    }

    fn read_reg_sz(root: HKEY, subkey: &str, value_name: Option<&str>) -> Result<Option<String>> {
        let subkey_w = to_wide(subkey);
        let mut hkey = HKEY::default();
        let status = unsafe {
            RegOpenKeyExW(root, PCWSTR(subkey_w.as_ptr()), 0, KEY_READ, &mut hkey)
        };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if status != ERROR_SUCCESS {
            return Err(MickyError::Registry(format!(
                "RegOpenKeyExW({subkey}) failed with code {}",
                status.0
            )));
        }

        let val_w = value_name.map(to_wide);
        let val_ptr = val_w
            .as_ref()
            .map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr()));

        let mut data_type = REG_VALUE_TYPE::default();
        let mut byte_len: u32 = 0;
        let query_len = unsafe {
            RegQueryValueExW(
                hkey,
                val_ptr,
                None,
                Some(&mut data_type),
                None,
                Some(&mut byte_len),
            )
        };
        if query_len == ERROR_FILE_NOT_FOUND {
            unsafe {
                let _ = RegCloseKey(hkey);
            }
            return Ok(None);
        }
        if query_len != ERROR_SUCCESS {
            unsafe {
                let _ = RegCloseKey(hkey);
            }
            return Err(MickyError::Registry(format!(
                "RegQueryValueExW({subkey}) size query failed: {}",
                query_len.0
            )));
        }

        let mut buf = vec![0u8; byte_len as usize];
        let query_data = unsafe {
            RegQueryValueExW(
                hkey,
                val_ptr,
                None,
                Some(&mut data_type),
                Some(buf.as_mut_ptr()),
                Some(&mut byte_len),
            )
        };
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        if query_data != ERROR_SUCCESS {
            return Err(MickyError::Registry(format!(
                "RegQueryValueExW({subkey}) read failed: {}",
                query_data.0
            )));
        }

        let u16s: Vec<u16> = buf
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let trimmed = match u16s.iter().position(|&c| c == 0) {
            Some(pos) => &u16s[..pos],
            None => &u16s[..],
        };
        Ok(Some(String::from_utf16_lossy(trimmed)))
    }

    fn write_reg_sz(
        root: HKEY,
        subkey: &str,
        value_name: Option<&str>,
        value: &str,
    ) -> Result<()> {
        let subkey_w = to_wide(subkey);
        let mut hkey = HKEY::default();
        let status = unsafe {
            RegCreateKeyExW(
                root,
                PCWSTR(subkey_w.as_ptr()),
                0,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                None,
                &mut hkey,
                None,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(MickyError::Registry(format!(
                "RegCreateKeyExW({subkey}) failed with code {}",
                status.0
            )));
        }

        let val_w = value_name.map(to_wide);
        let val_ptr = val_w
            .as_ref()
            .map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr()));
        let data_w = to_wide(value);
        let data_bytes: &[u8] = unsafe {
            std::slice::from_raw_parts(data_w.as_ptr() as *const u8, data_w.len() * 2)
        };

        let set_status =
            unsafe { RegSetValueExW(hkey, val_ptr, 0, REG_SZ, Some(data_bytes)) };
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        if set_status != ERROR_SUCCESS {
            return Err(MickyError::Registry(format!(
                "RegSetValueExW({subkey}) failed with code {}",
                set_status.0
            )));
        }
        Ok(())
    }

    fn write_reg_dword(root: HKEY, subkey: &str, value_name: &str, value: u32) -> Result<()> {
        let subkey_w = to_wide(subkey);
        let mut hkey = HKEY::default();
        let status = unsafe {
            RegCreateKeyExW(
                root,
                PCWSTR(subkey_w.as_ptr()),
                0,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                None,
                &mut hkey,
                None,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(MickyError::Registry(format!(
                "RegCreateKeyExW({subkey}) failed with code {}",
                status.0
            )));
        }

        let val_w = to_wide(value_name);
        let bytes = value.to_le_bytes();
        let set_status = unsafe {
            RegSetValueExW(hkey, PCWSTR(val_w.as_ptr()), 0, REG_DWORD, Some(&bytes))
        };
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        if set_status != ERROR_SUCCESS {
            return Err(MickyError::Registry(format!(
                "RegSetValueExW({subkey}) DWORD failed with code {}",
                set_status.0
            )));
        }
        Ok(())
    }

    fn delete_reg_value(root: HKEY, subkey: &str, value_name: &str) -> Result<()> {
        let subkey_w = to_wide(subkey);
        let mut hkey = HKEY::default();
        let status = unsafe {
            RegOpenKeyExW(root, PCWSTR(subkey_w.as_ptr()), 0, KEY_WRITE, &mut hkey)
        };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        if status != ERROR_SUCCESS {
            return Err(MickyError::Registry(format!(
                "RegOpenKeyExW({subkey}) failed with code {}",
                status.0
            )));
        }
        let val_w = to_wide(value_name);
        let del = unsafe { RegDeleteValueW(hkey, PCWSTR(val_w.as_ptr())) };
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        if del != ERROR_SUCCESS && del != ERROR_FILE_NOT_FOUND {
            return Err(MickyError::Registry(format!(
                "RegDeleteValueW({subkey}\\{value_name}) failed with code {}",
                del.0
            )));
        }
        Ok(())
    }

    fn delete_reg_tree(root: HKEY, subkey: &str) -> Result<()> {
        let subkey_w = to_wide(subkey);
        let status = unsafe { RegDeleteTreeW(root, PCWSTR(subkey_w.as_ptr())) };
        if status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND {
            return Err(MickyError::Registry(format!(
                "RegDeleteTreeW({subkey}) failed with code {}",
                status.0
            )));
        }
        Ok(())
    }

    pub fn notify_shell_assoc_changed() {
        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
        }
    }

    /// Resolve a human-readable name for a conflicting CLSID from HKCR\CLSID\{...}.
    fn lookup_clsid_name(clsid: &str) -> String {
        let key = format!("CLSID\\{clsid}");
        if let Ok(Some(name)) = read_reg_sz(HKEY_CLASSES_ROOT, &key, None) {
            if !name.trim().is_empty() {
                return name;
            }
        }
        clsid.to_string()
    }

    /// Detect conflicting third-party thumbnail handlers (e.g. SageThumbs, Icaros, PSD Codec)
    /// registered under HKCU or HKLM for any of our supported extensions.
    pub fn detect_conflicts() -> Vec<HandlerConflict> {
        let mut out = Vec::new();
        for &ext in ALL_EXTENSIONS {
            let subkey = ext_shellex_subkey(ext, THUMBNAIL_PROVIDER_IID_STR);
            // Check HKCU first, then HKLM
            for (hkey, scope_label) in [
                (HKEY_CURRENT_USER, "HKCU"),
                (HKEY_LOCAL_MACHINE, "HKLM"),
            ] {
                if let Ok(Some(val)) = read_reg_sz(hkey, &subkey, None) {
                    let trimmed = val.trim();
                    if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case(CLSID_STR) {
                        out.push(HandlerConflict {
                            extension: ext.to_string(),
                            existing_clsid: trimmed.to_string(),
                            handler_name: lookup_clsid_name(trimmed),
                            scope: scope_label.to_string(),
                        });
                    }
                }
            }
        }
        out
    }

    /// Register MickyView's Thumbnail Provider, Preview Pane Handler, and InfoTip Handler CLSIDs
    /// with process isolation (`DisableProcessIsolation = 0`).
    pub fn register_clsid(scope: RegistrationScope, dll_path: &Path) -> Result<()> {
        let root = root_hkey(scope);
        let dll_str = dll_path.to_string_lossy();

        // 1. Thumbnail Provider CLSID
        let thumb_key = clsid_subkey(CLSID_STR);
        write_reg_sz(root, &thumb_key, None, APP_NAME)?;
        write_reg_dword(root, &thumb_key, "DisableProcessIsolation", 0)?;
        write_reg_sz(root, &inproc_subkey(CLSID_STR), None, &dll_str)?;
        write_reg_sz(
            root,
            &inproc_subkey(CLSID_STR),
            Some("ThreadingModel"),
            THREADING_MODEL,
        )?;

        // 2. Preview Pane Handler CLSID (hosted in prevhost.exe via AppID)
        let prev_key = clsid_subkey(PREVIEW_CLSID_STR);
        write_reg_sz(root, &prev_key, None, "MickyView Preview Handler")?;
        write_reg_sz(root, &prev_key, Some("DisplayName"), "MickyView Preview")?;
        // Standard 64-bit Windows Preview Handler Surrogate Host AppID
        write_reg_sz(
            root,
            &prev_key,
            Some("AppID"),
            "{6d2b5079-2f0b-48dd-ab7f-97cec514d30b}",
        )?;
        write_reg_dword(root, &prev_key, "DisableLowILProcessIsolation", 0)?;
        write_reg_sz(root, &inproc_subkey(PREVIEW_CLSID_STR), None, &dll_str)?;
        write_reg_sz(
            root,
            &inproc_subkey(PREVIEW_CLSID_STR),
            Some("ThreadingModel"),
            THREADING_MODEL,
        )?;
        write_reg_sz(
            root,
            preview_handlers_list_subkey(),
            Some(PREVIEW_CLSID_STR),
            "MickyView Preview Handler",
        )?;

        // 3. InfoTip (Hover Metadata) Handler CLSID
        let tip_key = clsid_subkey(INFOTIP_CLSID_STR);
        write_reg_sz(root, &tip_key, None, "MickyView InfoTip Handler")?;
        write_reg_sz(root, &inproc_subkey(INFOTIP_CLSID_STR), None, &dll_str)?;
        write_reg_sz(
            root,
            &inproc_subkey(INFOTIP_CLSID_STR),
            Some("ThreadingModel"),
            THREADING_MODEL,
        )?;

        Ok(())
    }

    fn register_shellex_slot(
        root: HKEY,
        ext: &str,
        iid: &str,
        our_clsid: &str,
        backup_map: &mut BTreeMap<String, Option<String>>,
    ) -> Result<()> {
        let subkey = ext_shellex_subkey(ext, iid);
        let existing = read_reg_sz(root, &subkey, None)?;
        let is_ours = existing
            .as_deref()
            .is_some_and(|v| v.eq_ignore_ascii_case(our_clsid));
        if !is_ours {
            backup_map
                .entry(ext.to_ascii_lowercase())
                .or_insert(existing);
        }
        write_reg_sz(root, &subkey, None, our_clsid)
    }

    fn unregister_shellex_slot(
        root: HKEY,
        ext: &str,
        iid: &str,
        our_clsid: &str,
        backup_map: &mut BTreeMap<String, Option<String>>,
    ) -> Result<()> {
        let subkey = ext_shellex_subkey(ext, iid);
        let key = ext.to_ascii_lowercase();
        let existing = read_reg_sz(root, &subkey, None)?;
        let is_ours = existing
            .as_deref()
            .is_some_and(|v| v.eq_ignore_ascii_case(our_clsid));
        if is_ours {
            match backup_map.remove(&key) {
                Some(Some(prev)) if !prev.is_empty() => {
                    write_reg_sz(root, &subkey, None, &prev)?;
                }
                _ => {
                    delete_reg_tree(root, &subkey)?;
                }
            }
        }
        Ok(())
    }

    /// Register MickyView (Thumbnail + Preview + InfoTip) for a specific extension,
    /// backing up any existing handler into `%APPDATA%\MickyView\backup.json`.
    /// Also sets `TypeOverlay = ""` and `Treatment = 0` so Windows Explorer does not draw
    /// an ugly blank white-page corner icon over the thumbnail.
    pub fn register_extension(scope: RegistrationScope, ext: &str) -> Result<()> {
        let root = root_hkey(scope);
        let mut backup = load_backup().unwrap_or_default();

        register_shellex_slot(
            root,
            ext,
            THUMBNAIL_PROVIDER_IID_STR,
            CLSID_STR,
            &mut backup.handlers,
        )?;
        register_shellex_slot(
            root,
            ext,
            PREVIEW_HANDLER_IID_STR,
            PREVIEW_CLSID_STR,
            &mut backup.preview_handlers,
        )?;
        register_shellex_slot(
            root,
            ext,
            QUERY_INFO_IID_STR,
            INFOTIP_CLSID_STR,
            &mut backup.infotip_handlers,
        )?;

        // Hide the default blank white-page corner overlay in Explorer thumbnails
        let ext_root = classes_subkey(ext);
        let _ = write_reg_sz(root, &ext_root, Some("TypeOverlay"), "");
        let _ = write_reg_dword(root, &ext_root, "Treatment", 0);

        save_backup(&backup)?;
        notify_shell_assoc_changed();
        Ok(())
    }

    /// Unregister MickyView for a specific extension and restore any backed-up handlers.
    pub fn unregister_extension(scope: RegistrationScope, ext: &str) -> Result<()> {
        let root = root_hkey(scope);
        let mut backup = load_backup().unwrap_or_default();

        unregister_shellex_slot(
            root,
            ext,
            THUMBNAIL_PROVIDER_IID_STR,
            CLSID_STR,
            &mut backup.handlers,
        )?;
        unregister_shellex_slot(
            root,
            ext,
            PREVIEW_HANDLER_IID_STR,
            PREVIEW_CLSID_STR,
            &mut backup.preview_handlers,
        )?;
        unregister_shellex_slot(
            root,
            ext,
            QUERY_INFO_IID_STR,
            INFOTIP_CLSID_STR,
            &mut backup.infotip_handlers,
        )?;

        let ext_root = classes_subkey(ext);
        let _ = delete_reg_value(root, &ext_root, "TypeOverlay");
        let _ = delete_reg_value(root, &ext_root, "Treatment");

        let _ = save_backup(&backup);
        notify_shell_assoc_changed();
        Ok(())
    }

    /// Full registration: CLSIDs + `.psd`, `.psb`, `.pdf`, `.ai` + `SHChangeNotify`.
    pub fn register_all(scope: RegistrationScope, dll_path: &Path) -> Result<()> {
        register_clsid(scope, dll_path)?;
        for &ext in ALL_EXTENSIONS {
            register_extension(scope, ext)?;
        }
        notify_shell_assoc_changed();
        Ok(())
    }

    /// Full unregistration: restores all extension handlers, removes CLSIDs, notifies Explorer.
    pub fn unregister_all(scope: RegistrationScope) -> Result<()> {
        for &ext in ALL_EXTENSIONS {
            unregister_extension(scope, ext)?;
        }
        let root = root_hkey(scope);
        let _ = delete_reg_value(root, preview_handlers_list_subkey(), PREVIEW_CLSID_STR);
        delete_reg_tree(root, &clsid_subkey(CLSID_STR))?;
        delete_reg_tree(root, &clsid_subkey(PREVIEW_CLSID_STR))?;
        delete_reg_tree(root, &clsid_subkey(INFOTIP_CLSID_STR))?;
        notify_shell_assoc_changed();
        Ok(())
    }

    /// Query current registration status for the given scope.
    pub fn get_registration_status(scope: RegistrationScope) -> Result<RegistrationStatus> {
        let root = root_hkey(scope);
        let dll_path = read_reg_sz(root, &inproc_subkey(CLSID_STR), None)?;
        let is_ext_enabled = |ext: &str| -> bool {
            read_reg_sz(root, &ext_shellex_subkey(ext, THUMBNAIL_PROVIDER_IID_STR), None)
                .ok()
                .flatten()
                .is_some_and(|v| v.eq_ignore_ascii_case(CLSID_STR))
        };

        Ok(RegistrationStatus {
            installed: dll_path.is_some(),
            scope: match scope {
                RegistrationScope::PerUser => "per_user".to_string(),
                RegistrationScope::MachineWide => "machine_wide".to_string(),
            },
            dll_path,
            psd_enabled: is_ext_enabled(EXT_PSD),
            psb_enabled: is_ext_enabled(EXT_PSB),
            pdf_enabled: is_ext_enabled(EXT_PDF),
            ai_enabled: is_ext_enabled(EXT_AI),
            conflicts: detect_conflicts(),
        })
    }

    /// Helper: returns default installed DLL path `%LOCALAPPDATA%\MickyView\MickyView.dll`.
    pub fn default_installed_dll_path() -> Result<PathBuf> {
        Ok(default_install_dir()?.join(DLL_FILE_NAME))
    }
}

#[cfg(windows)]
pub use win_reg::*;

#[cfg(not(windows))]
mod non_win_reg {
    use super::*;

    pub fn register_all(_scope: RegistrationScope, _dll_path: &Path) -> Result<()> {
        Ok(())
    }

    pub fn unregister_all(_scope: RegistrationScope) -> Result<()> {
        Ok(())
    }

    pub fn register_extension(_scope: RegistrationScope, _ext: &str) -> Result<()> {
        Ok(())
    }

    pub fn unregister_extension(_scope: RegistrationScope, _ext: &str) -> Result<()> {
        Ok(())
    }

    pub fn get_registration_status(_scope: RegistrationScope) -> Result<RegistrationStatus> {
        Ok(RegistrationStatus {
            installed: true,
            scope: "macos".to_string(),
            dll_path: None,
            psd_enabled: true,
            psb_enabled: true,
            pdf_enabled: true,
            ai_enabled: true,
            conflicts: Vec::new(),
        })
    }
}

#[cfg(not(windows))]
pub use non_win_reg::*;
