#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use base64::Engine as _;
use mickyview_core::constants::{
    ALL_EXTENSIONS, APPDATA_DIR_NAME, APP_VERSION, DLL_FILE_NAME, GITHUB_RELEASES_API,
    GITHUB_RELEASES_URL, PDFIUM_FILE_NAME,
};
use mickyview_core::image_ops::encode_bgra_as_png;
use mickyview_core::registration::{
    default_install_dir, get_registration_status, register_all, register_extension,
    unregister_all, unregister_extension, RegistrationScope, RegistrationStatus,
};
use mickyview_core::render_file_with_info;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use tauri::{AppHandle, Emitter};

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Serialize)]
struct PreviewResponse {
    png_base64: String,
    width: u32,
    height: u32,
    orig_width: u32,
    orig_height: u32,
    format: String,
    color_mode: String,
    page_count: Option<u32>,
    used_embedded_thumb: bool,
    elapsed_ms: u64,
    file_name: String,
}

#[derive(Serialize, Clone)]
struct ProgressPayload {
    percent: u8,
    message: String,
}

#[derive(Serialize, Clone)]
struct UpdateInfo {
    current_version: String,
    latest_version: String,
    asset_name: String,
    download_url: String,
    release_url: String,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    html_url: Option<String>,
    assets: Vec<GhAsset>,
}

fn parse_semver(s: &str) -> Option<(u32, u32, u32)> {
    let clean = s.trim().trim_start_matches(['v', 'V']);
    let mut parts = clean.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    let patch_str = parts.next().unwrap_or("0");
    let patch_num = patch_str
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .unwrap_or("0")
        .parse::<u32>()
        .ok()?;
    Some((major, minor, patch_num))
}

fn locate_source_file(file_name: &str) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(file_name));
            // macOS .app bundle: Contents/MacOS -> Contents/Frameworks & Contents/Resources
            if let Some(contents) = dir.parent() {
                candidates.push(contents.join("Frameworks").join(file_name));
                candidates.push(contents.join("Resources").join(file_name));
            }
        }
    }
    if let Ok(install_dir) = default_install_dir() {
        candidates.push(install_dir.join(file_name));
    }
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    candidates.push(manifest_dir.join("../../../target/release").join(file_name));
    candidates.push(manifest_dir.join("../../../assets").join(file_name));

    candidates.into_iter().find(|p| p.is_file())
}

#[tauri::command]
fn is_uninstall_mode() -> bool {
    std::env::args().any(|a| a.eq_ignore_ascii_case("--uninstall"))
}

#[tauri::command]
fn get_status() -> Result<RegistrationStatus, String> {
    get_registration_status(RegistrationScope::PerUser).map_err(|e| e.to_string())
}

#[tauri::command]
fn resolve_conflicts() -> Result<RegistrationStatus, String> {
    let dll = locate_source_file(DLL_FILE_NAME)
        .ok_or_else(|| format!("لم يتم العثور على {DLL_FILE_NAME}."))?;
    register_all(RegistrationScope::PerUser, &dll).map_err(|e| e.to_string())?;
    get_registration_status(RegistrationScope::PerUser).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_extension_enabled(ext: String, enabled: bool) -> Result<RegistrationStatus, String> {
    let ext_lower = ext.to_ascii_lowercase();
    if !ALL_EXTENSIONS.contains(&ext_lower.as_str()) {
        return Err("صيغة غير مدعومة.".to_string());
    }
    if enabled {
        register_extension(RegistrationScope::PerUser, &ext_lower).map_err(|e| e.to_string())?;
    } else {
        unregister_extension(RegistrationScope::PerUser, &ext_lower)
            .map_err(|e| e.to_string())?;
    }
    get_registration_status(RegistrationScope::PerUser).map_err(|e| e.to_string())
}

#[tauri::command]
fn clear_thumbnail_cache() -> Result<u32, String> {
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/F", "/IM", "explorer.exe"])
            .creation_flags(CREATE_NO_WINDOW)
            .status();

        std::thread::sleep(std::time::Duration::from_millis(1200));

        let mut deleted: u32 = 0;
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let cache_dir = PathBuf::from(local)
                .join("Microsoft")
                .join("Windows")
                .join("Explorer");
            if let Ok(entries) = std::fs::read_dir(&cache_dir) {
                for entry in entries.flatten() {
                    let name = entry.file_name();
                    let name_str = name.to_string_lossy().to_ascii_lowercase();
                    if name_str.starts_with("thumbcache_") && name_str.ends_with(".db") {
                        if std::fs::remove_file(entry.path()).is_ok() {
                            deleted += 1;
                        }
                    }
                }
            }
        }

        Command::new("explorer.exe")
            .spawn()
            .map_err(|e| format!("فشل إعادة تشغيل مستكشف الملفات: {e}"))?;

        Ok(deleted)
    }

    #[cfg(not(windows))]
    {
        let _ = Command::new("qlmanage").arg("-r").arg("cache").status();
        Ok(0)
    }
}

#[tauri::command]
fn pick_preview_file() -> Option<String> {
    rfd::FileDialog::new()
        .add_filter("PSD, PSB, PDF & AI", &["psd", "psb", "pdf", "ai"])
        .pick_file()
        .map(|p| p.to_string_lossy().into_owned())
}

#[tauri::command]
fn render_preview(path: String, max_size: u32) -> Result<PreviewResponse, String> {
    let file_path = Path::new(&path);
    let pdfium_dir =
        locate_source_file(PDFIUM_FILE_NAME).and_then(|p| p.parent().map(Path::to_path_buf));

    let out = render_file_with_info(file_path, max_size, pdfium_dir.as_deref())
        .map_err(|e| e.to_string())?;
    let png = encode_bgra_as_png(&out.bitmap).map_err(|e| e.to_string())?;
    let png_base64 = base64::engine::general_purpose::STANDARD.encode(png);
    let file_name = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file")
        .to_string();

    let format = if out.format == "PDF"
        && file_path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ai"))
    {
        "AI".to_string()
    } else {
        out.format
    };

    Ok(PreviewResponse {
        png_base64,
        width: out.bitmap.width,
        height: out.bitmap.height,
        orig_width: out.orig_width,
        orig_height: out.orig_height,
        format,
        color_mode: out.color_mode,
        page_count: out.page_count,
        used_embedded_thumb: out.used_embedded_thumb,
        elapsed_ms: out.elapsed_ms,
        file_name,
    })
}

// ---------------------------------------------------------------------------
// GitHub Releases Auto-Updater
// ---------------------------------------------------------------------------

#[tauri::command]
async fn check_for_update() -> Result<Option<UpdateInfo>, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<Option<UpdateInfo>, String> {
        let agent = ureq::AgentBuilder::new()
            .timeout(std::time::Duration::from_secs(6))
            .build();
        let resp = match agent
            .get(GITHUB_RELEASES_API)
            .set("User-Agent", &format!("MickyView/{APP_VERSION}"))
            .set("Accept", "application/vnd.github+json")
            .call()
        {
            Ok(r) => r,
            Err(_) => return Ok(None), // Offline or no release yet -> stay silent
        };

        let release: GhRelease = match resp.into_json() {
            Ok(r) => r,
            Err(_) => return Ok(None),
        };

        let current = parse_semver(APP_VERSION).unwrap_or((0, 0, 0));
        let latest = match parse_semver(&release.tag_name) {
            Some(v) => v,
            None => return Ok(None),
        };

        if latest <= current {
            return Ok(None);
        }

        let asset = release.assets.iter().find(|a| {
            let lower = a.name.to_ascii_lowercase();
            #[cfg(windows)]
            {
                lower.starts_with("mickyviewsetup") && lower.ends_with(".exe")
            }
            #[cfg(target_os = "macos")]
            {
                lower.ends_with(".dmg")
            }
            #[cfg(all(not(windows), not(target_os = "macos")))]
            {
                let _ = lower;
                false
            }
        });

        let Some(asset) = asset else {
            return Ok(None);
        };

        Ok(Some(UpdateInfo {
            current_version: APP_VERSION.to_string(),
            latest_version: release.tag_name.trim_start_matches(['v', 'V']).to_string(),
            asset_name: asset.name.clone(),
            download_url: asset.browser_download_url.clone(),
            release_url: release
                .html_url
                .unwrap_or_else(|| GITHUB_RELEASES_URL.to_string()),
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn download_and_install_update(
    app: AppHandle,
    download_url: String,
    asset_name: String,
) -> Result<(), String> {
    let app_clone = app.clone();
    let installer_path = tauri::async_runtime::spawn_blocking(move || -> Result<PathBuf, String> {
        let _ = app_clone.emit(
            "update-progress",
            ProgressPayload {
                percent: 5,
                message: "جارٍ الاتصال بـ GitHub...".to_string(),
            },
        );

        let agent = ureq::AgentBuilder::new()
            .timeout(std::time::Duration::from_secs(120))
            .build();
        let resp = agent
            .get(&download_url)
            .set("User-Agent", &format!("MickyView/{APP_VERSION}"))
            .call()
            .map_err(|e| format!("فشل تنزيل التحديث: {e}"))?;

        let total: u64 = resp
            .header("Content-Length")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);

        let dest = std::env::temp_dir().join(&asset_name);
        let mut file =
            std::fs::File::create(&dest).map_err(|e| format!("فشل إنشاء ملف التحديث: {e}"))?;
        let mut reader = resp.into_reader();
        let mut buf = [0u8; 64 * 1024];
        let mut downloaded: u64 = 0;
        let mut last_pct: u8 = 0;

        loop {
            let n = reader
                .read(&mut buf)
                .map_err(|e| format!("انقطع تنزيل التحديث: {e}"))?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n])
                .map_err(|e| format!("فشل حفظ ملف التحديث: {e}"))?;
            downloaded += n as u64;

            let pct = if total > 0 {
                ((downloaded * 95) / total).clamp(5, 95) as u8
            } else {
                50
            };
            if pct != last_pct {
                last_pct = pct;
                let _ = app_clone.emit(
                    "update-progress",
                    ProgressPayload {
                        percent: pct,
                        message: format!("جارٍ تنزيل التحديث ({pct}%)..."),
                    },
                );
            }
        }
        let _ = file.flush();
        drop(file);

        let _ = app_clone.emit(
            "update-progress",
            ProgressPayload {
                percent: 100,
                message: "جارٍ تشغيل المثبّت الذكي...".to_string(),
            },
        );
        Ok(dest)
    })
    .await
    .map_err(|e| e.to_string())??;

    #[cfg(windows)]
    {
        Command::new(&installer_path)
            .spawn()
            .map_err(|e| format!("فشل تشغيل مثبّت التحديث: {e}"))?;
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(&installer_path)
            .spawn()
            .map_err(|e| format!("فشل فتح ملف التحديث: {e}"))?;
    }

    app.exit(0);
    Ok(())
}

// ---------------------------------------------------------------------------
// Built-in Uninstaller Mode (`--uninstall`)
// ---------------------------------------------------------------------------

fn emit_uninstall(app: &AppHandle, percent: u8, message: &str) {
    let _ = app.emit(
        "uninstall-progress",
        ProgressPayload {
            percent,
            message: message.to_string(),
        },
    );
}

#[tauri::command]
async fn perform_full_uninstall(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        emit_uninstall(&app, 20, "جارٍ إلغاء تسجيل الإضافة واستعادة إعدادات ويندوز...");
        let _ = unregister_all(RegistrationScope::PerUser);

        #[cfg(windows)]
        {
            emit_uninstall(&app, 45, "جارٍ حذف الاختصارات وإدخال إعدادات ويندوز...");
            let cleanup_ps = r#"
                Remove-Item -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\MickyView' -Recurse -Force -ErrorAction SilentlyContinue
                $sm = Join-Path ([Environment]::GetFolderPath('Programs')) 'MickyView.lnk'
                $dt = Join-Path ([Environment]::GetFolderPath('Desktop')) 'MickyView.lnk'
                Remove-Item -Path $sm -Force -ErrorAction SilentlyContinue
                Remove-Item -Path $dt -Force -ErrorAction SilentlyContinue
            "#;
            let _ = Command::new("powershell.exe")
                .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", cleanup_ps])
                .creation_flags(CREATE_NO_WINDOW)
                .status();
        }

        emit_uninstall(&app, 70, "جارٍ حذف بيانات البرنامج الاحتياطية...");
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let _ = std::fs::remove_dir_all(PathBuf::from(appdata).join(APPDATA_DIR_NAME));
        }

        emit_uninstall(
            &app,
            100,
            "تم إلغاء التثبيت بنجاح — سيتم حذف مجلد البرنامج عند الإغلاق.",
        );
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn finish_uninstall_and_exit(app: AppHandle) {
    #[cfg(windows)]
    if let Ok(install_dir) = default_install_dir() {
        let dir_str = install_dir.to_string_lossy().replace('\'', "''");
        let inner_ps = format!(
            "Start-Sleep -Milliseconds 900; \
             Stop-Process -Name explorer -Force -ErrorAction SilentlyContinue; \
             Start-Sleep -Milliseconds 1000; \
             Remove-Item -Path ''{dir_str}'' -Recurse -Force -ErrorAction SilentlyContinue; \
             Remove-Item -Path ''HKLM:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\MickyView'' -Recurse -Force -ErrorAction SilentlyContinue; \
             Remove-Item -Path ''HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\MickyView'' -Recurse -Force -ErrorAction SilentlyContinue; \
             $c = Join-Path $env:LOCALAPPDATA ''Microsoft\\Windows\\Explorer''; \
             Get-ChildItem -Path $c -Filter ''thumbcache_*.db'' -Force -ErrorAction SilentlyContinue | Remove-Item -Force -ErrorAction SilentlyContinue; \
             Start-Process explorer.exe"
        );
        let launcher = format!(
            "Start-Process powershell.exe -Verb RunAs -WindowStyle Hidden -ArgumentList '-NoProfile -WindowStyle Hidden -Command \"{inner_ps}\"'"
        );
        let _ = Command::new("powershell.exe")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &launcher])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    app.exit(0);
}

#[tauri::command]
fn close_app(app: AppHandle) {
    app.exit(0);
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            is_uninstall_mode,
            get_status,
            resolve_conflicts,
            set_extension_enabled,
            clear_thumbnail_cache,
            pick_preview_file,
            render_preview,
            check_for_update,
            download_and_install_update,
            perform_full_uninstall,
            finish_uninstall_and_exit,
            close_app,
        ])
        .run(tauri::generate_context!())
        .expect("error while running MickyView Manager");
}
