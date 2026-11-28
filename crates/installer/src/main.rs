#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use flate2::read::ZlibDecoder;
use mickyview_core::constants::{APP_NAME, APP_VERSION, DLL_FILE_NAME};
use mickyview_core::registration::{default_install_dir, register_all, RegistrationScope};
use serde::Serialize;
use std::fs;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use tauri::{AppHandle, Emitter};
use windows::core::PCWSTR;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_WRITE,
    REG_OPTION_NON_VOLATILE, REG_SZ,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static PAYLOAD_ZLIB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.zlib"));

#[derive(Serialize)]
struct InstallerInfo {
    version: String,
    install_dir: String,
    is_upgrade: bool,
}

#[derive(Serialize, Clone)]
struct ProgressEvent {
    percent: u8,
    message: String,
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn emit_progress(app: &AppHandle, percent: u8, message: &str) {
    let _ = app.emit(
        "install-progress",
        ProgressEvent {
            percent,
            message: message.to_string(),
        },
    );
}

fn extract_payload(install_dir: &Path) -> Result<(), String> {
    let mut dec = ZlibDecoder::new(PAYLOAD_ZLIB);
    let mut raw = Vec::new();
    dec.read_to_end(&mut raw)
        .map_err(|e| format!("فشل فك ضغط الملفات: {e}"))?;

    let mut off = 0usize;
    let read_u32 = |buf: &[u8], o: &mut usize| -> Result<u32, String> {
        if *o + 4 > buf.len() {
            return Err("ملف التثبيت تالف.".to_string());
        }
        let v = u32::from_le_bytes([buf[*o], buf[*o + 1], buf[*o + 2], buf[*o + 3]]);
        *o += 4;
        Ok(v)
    };
    let read_u64 = |buf: &[u8], o: &mut usize| -> Result<u64, String> {
        if *o + 8 > buf.len() {
            return Err("ملف التثبيت تالف.".to_string());
        }
        let v = u64::from_le_bytes([
            buf[*o],
            buf[*o + 1],
            buf[*o + 2],
            buf[*o + 3],
            buf[*o + 4],
            buf[*o + 5],
            buf[*o + 6],
            buf[*o + 7],
        ]);
        *o += 8;
        Ok(v)
    };

    let count = read_u32(&raw, &mut off)?;
    for _ in 0..count {
        let name_len = read_u32(&raw, &mut off)? as usize;
        if off + name_len > raw.len() {
            return Err("ملف التثبيت تالف.".to_string());
        }
        let name = std::str::from_utf8(&raw[off..off + name_len])
            .map_err(|_| "اسم ملف غير صالح.".to_string())?;
        off += name_len;

        let data_len = read_u64(&raw, &mut off)? as usize;
        if off + data_len > raw.len() {
            return Err("ملف التثبيت تالف.".to_string());
        }
        let data = &raw[off..off + data_len];
        off += data_len;

        let target = install_dir.join(name);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("فشل إنشاء المجلد: {e}"))?;
        }
        fs::write(&target, data).map_err(|e| format!("فشل كتابة {}: {e}", target.display()))?;
    }
    Ok(())
}

fn write_uninstall_entry(install_dir: &Path) {
    let subkey = to_wide("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\MickyView");
    let mut hkey = HKEY::default();
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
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
        return;
    }

    let set_sz = |name: &str, val: &str| {
        let n = to_wide(name);
        let v = to_wide(val);
        let bytes = unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2) };
        unsafe {
            let _ = RegSetValueExW(hkey, PCWSTR(n.as_ptr()), 0, REG_SZ, Some(bytes));
        }
    };

    let mgr = install_dir.join("MickyViewManager.exe");
    let uninstall_cmd = format!("\"{}\" --uninstall", mgr.display());

    set_sz("DisplayName", APP_NAME);
    set_sz("DisplayVersion", APP_VERSION);
    set_sz("Publisher", "Michael Maged (MickyView)");
    set_sz("InstallLocation", &install_dir.to_string_lossy());
    set_sz("DisplayIcon", &mgr.to_string_lossy());
    set_sz("UninstallString", &uninstall_cmd);

    unsafe {
        let _ = RegCloseKey(hkey);
    }
}

fn create_shortcuts(install_dir: &Path, desktop_shortcut: bool) {
    let exe = install_dir.join("MickyViewManager.exe");
    let desktop_cmd = if desktop_shortcut {
        format!(
            "; $dt = [Environment]::GetFolderPath('Desktop'); \
             $s2 = $ws.CreateShortcut((Join-Path $dt 'MickyView.lnk')); \
             $s2.TargetPath = '{0}'; $s2.WorkingDirectory = '{1}'; $s2.Save()",
            exe.display(),
            install_dir.display()
        )
    } else {
        String::new()
    };

    let ps = format!(
        "$ws = New-Object -ComObject WScript.Shell; \
         $sm = [Environment]::GetFolderPath('Programs'); \
         $s1 = $ws.CreateShortcut((Join-Path $sm 'MickyView.lnk')); \
         $s1.TargetPath = '{0}'; $s1.WorkingDirectory = '{1}'; $s1.Save(){2}",
        exe.display(),
        install_dir.display(),
        desktop_cmd
    );
    let _ = Command::new("powershell.exe")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
        .status();
}

fn legacy_localappdata_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join(APP_NAME))
}

#[tauri::command]
fn get_installer_info() -> Result<InstallerInfo, String> {
    let dir = default_install_dir().map_err(|e| e.to_string())?;
    let legacy_exists = legacy_localappdata_dir().is_some_and(|p| p.exists());
    let is_upgrade = dir.exists() || legacy_exists;
    Ok(InstallerInfo {
        version: APP_VERSION.to_string(),
        install_dir: dir.to_string_lossy().into_owned(),
        is_upgrade,
    })
}

#[tauri::command]
async fn run_installation(app: AppHandle, desktop_shortcut: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let install_dir = default_install_dir().map_err(|e| e.to_string())?;
        let legacy_dir = legacy_localappdata_dir();
        let has_existing = install_dir.exists() || legacy_dir.as_ref().is_some_and(|p| p.exists());

        let mut stopped_explorer = false;
        if has_existing {
            emit_progress(&app, 10, "تم اكتشاف إصدار سابق — جارٍ إيقاف العمليات القديمة...");
            let _ = Command::new("taskkill")
                .args(["/F", "/IM", "MickyViewManager.exe"])
                .creation_flags(CREATE_NO_WINDOW)
                .status();
            let _ = Command::new("taskkill")
                .args(["/F", "/IM", "explorer.exe"])
                .creation_flags(CREATE_NO_WINDOW)
                .status();
            stopped_explorer = true;
            std::thread::sleep(std::time::Duration::from_millis(1200));

            emit_progress(&app, 25, "جارٍ حذف ملفات الإصدار القديم بالكامل...");
            if install_dir.exists() {
                let _ = fs::remove_dir_all(&install_dir);
            }
            if let Some(ref leg) = legacy_dir {
                if leg != &install_dir && leg.exists() {
                    let _ = fs::remove_dir_all(leg);
                }
            }
            // Remove any legacy HKCU uninstall entry so Windows Settings has no duplicate
            let _ = Command::new("powershell.exe")
                .args([
                    "-NoProfile",
                    "-WindowStyle",
                    "Hidden",
                    "-Command",
                    "Remove-Item -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\MickyView' -Recurse -Force -ErrorAction SilentlyContinue",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .status();
        }

        emit_progress(&app, 40, "جارٍ تجهيز مجلد التثبيت الجديد...");
        fs::create_dir_all(&install_dir).map_err(|e| format!("فشل إنشاء المجلد: {e}"))?;

        emit_progress(&app, 60, "جارٍ فك ضغط ونسخ ملفات MickyView الجديدة...");
        extract_payload(&install_dir)?;

        emit_progress(&app, 80, "جارٍ تسجيل إضافة مستكشف الملفات...");
        let dll_path = install_dir.join(DLL_FILE_NAME);
        register_all(RegistrationScope::PerUser, &dll_path).map_err(|e| e.to_string())?;

        emit_progress(&app, 92, "جارٍ إنشاء الاختصارات وتسجيل البرنامج...");
        write_uninstall_entry(&install_dir);
        create_shortcuts(&install_dir, desktop_shortcut);

        if stopped_explorer {
            let _ = Command::new("explorer.exe").spawn();
        }

        emit_progress(&app, 100, "اكتمل التثبيت بنجاح!");
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn launch_manager_and_exit(app: AppHandle, launch: bool) {
    if launch {
        if let Ok(dir) = default_install_dir() {
            let _ = Command::new(dir.join("MickyViewManager.exe")).spawn();
        }
    }
    app.exit(0);
}

#[tauri::command]
fn close_installer(app: AppHandle) {
    app.exit(0);
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            get_installer_info,
            run_installation,
            launch_manager_and_exit,
            close_installer,
        ])
        .run(tauri::generate_context!())
        .expect("error while running MickyView Setup");
}
