const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const elMainView = document.getElementById("main-view");
const elSupportView = document.getElementById("support-view");
const elUninstallView = document.getElementById("uninstall-view");

const elBtnSupport = document.getElementById("btn-support");
const elUpdateBanner = document.getElementById("update-banner");
const elUpdateText = document.getElementById("update-text");
const elBtnUpdateNow = document.getElementById("btn-update-now");
let pendingUpdate = null;
const elBtnBack = document.getElementById("btn-back");
const elBtnWallet = document.getElementById("btn-wallet");
const elWalletBox = document.getElementById("wallet-number-box");
const elWalletNumber = document.getElementById("wallet-number");
const elBtnCopyWallet = document.getElementById("btn-copy-wallet");
const elBtnCopyPaypal = document.getElementById("btn-copy-paypal");
const elSupportToast = document.getElementById("support-toast");

const elConflictRow = document.getElementById("conflict-row");
const elConflictText = document.getElementById("conflict-text");
const elBtnFixConflict = document.getElementById("btn-fix-conflict");
const elTogglePsd = document.getElementById("toggle-psd");
const elTogglePsb = document.getElementById("toggle-psb");
const elTogglePdf = document.getElementById("toggle-pdf");
const elToggleAi = document.getElementById("toggle-ai");
const elBtnCache = document.getElementById("btn-cache");
const elBtnPick = document.getElementById("btn-pick");
const elPreviewBox = document.getElementById("preview-box");
const elPreviewImg = document.getElementById("preview-img");
const elPreviewPlaceholder = document.getElementById("preview-placeholder");
const elPreviewDesc = document.getElementById("preview-desc");
const elPreviewMeta = document.getElementById("preview-meta");
const elStatusBar = document.getElementById("status-bar");
const elModal = document.getElementById("confirm-modal");
const elBtnConfirmYes = document.getElementById("btn-confirm-yes");
const elBtnConfirmNo = document.getElementById("btn-confirm-no");

// Uninstaller elements
const elUnConfirm = document.getElementById("un-step-confirm");
const elUnProgress = document.getElementById("un-step-progress");
const elUnDone = document.getElementById("un-step-done");
const elUnMsg = document.getElementById("un-progress-msg");
const elUnFill = document.getElementById("un-progress-fill");
const elUnPct = document.getElementById("un-progress-pct");
const elBtnDoUninstall = document.getElementById("btn-do-uninstall");
const elBtnCancelUninstall = document.getElementById("btn-cancel-uninstall");
const elBtnFinishUninstall = document.getElementById("btn-finish-uninstall");

let state = {
  installed: false,
  psd_enabled: false,
  psb_enabled: false,
  pdf_enabled: false,
  ai_enabled: false,
  conflicts: [],
};

// --- Support Page Navigation ---
elBtnSupport.addEventListener("click", () => {
  elMainView.hidden = true;
  elSupportView.hidden = false;
  elSupportToast.textContent = "";
});

elBtnBack.addEventListener("click", () => {
  elSupportView.hidden = true;
  elMainView.hidden = false;
});

elBtnWallet.addEventListener("click", () => {
  elWalletBox.hidden = !elWalletBox.hidden;
});

async function copyText(text, label) {
  try {
    await navigator.clipboard.writeText(text);
    elSupportToast.textContent = `تم نسخ ${label}.`;
  } catch {
    elSupportToast.textContent = text;
  }
}

elBtnCopyWallet.addEventListener("click", () => {
  copyText(elWalletNumber.textContent.trim(), "رقم المحفظة");
});

elBtnCopyPaypal.addEventListener("click", () => {
  copyText("https://paypal.me/MichaelMaged16", "رابط PayPal");
});

// --- Uninstaller Mode ---
listen("uninstall-progress", (event) => {
  const { percent, message } = event.payload;
  elUnFill.style.width = `${percent}%`;
  elUnPct.textContent = `${percent}%`;
  elUnMsg.textContent = message;
});

elBtnCancelUninstall.addEventListener("click", () => {
  invoke("close_app");
});

elBtnDoUninstall.addEventListener("click", async () => {
  elUnConfirm.hidden = true;
  elUnProgress.hidden = false;
  try {
    await invoke("perform_full_uninstall");
    elUnProgress.hidden = true;
    elUnDone.hidden = false;
  } catch (err) {
    elUnMsg.textContent = `حدث خطأ: ${err}`;
  }
});

elBtnFinishUninstall.addEventListener("click", () => {
  invoke("finish_uninstall_and_exit");
});

// --- Main Page Logic ---
function setStatus(msg) {
  elStatusBar.textContent = msg || "";
}

function renderState() {
  elTogglePsd.checked = state.psd_enabled;
  elTogglePsb.checked = state.psb_enabled;
  elTogglePdf.checked = state.pdf_enabled;
  elToggleAi.checked = state.ai_enabled;

  elTogglePsd.disabled = false;
  elTogglePsb.disabled = false;
  elTogglePdf.disabled = false;
  elToggleAi.disabled = false;

  if (state.conflicts && state.conflicts.length > 0) {
    const list = state.conflicts
      .map((c) => `${c.extension.toUpperCase()} (${c.handler_name})`)
      .join("، ");
    elConflictText.textContent = `تعارض مكتشف: ${list}`;
    elConflictRow.hidden = false;
  } else {
    elConflictRow.hidden = true;
  }
}

async function refreshStatus() {
  try {
    state = await invoke("get_status");
    renderState();
  } catch (err) {
    setStatus(`تعذّر قراءة الحالة: ${err}`);
  }
}

elBtnFixConflict.addEventListener("click", async () => {
  elBtnFixConflict.disabled = true;
  try {
    setStatus("جارٍ تعيين MickyView كمعالج افتراضي...");
    state = await invoke("resolve_conflicts");
    renderState();
    setStatus("تم حل التعارض — اضغط «تحديث الآن» لتطبيق التغيير.");
  } catch (err) {
    setStatus(`تعذّر حل التعارض: ${err}`);
  } finally {
    elBtnFixConflict.disabled = false;
  }
});

async function handleToggle(ext, enabled) {
  elTogglePsd.disabled = true;
  elTogglePsb.disabled = true;
  elTogglePdf.disabled = true;
  elToggleAi.disabled = true;
  try {
    state = await invoke("set_extension_enabled", { ext, enabled });
    renderState();
    setStatus(
      enabled
        ? `تم تفعيل ${ext.toUpperCase()} — اضغط «تحديث الآن» لتحديث العرض في مستكشف الملفات.`
        : `تم إيقاف ${ext.toUpperCase()} — اضغط «تحديث الآن» لإخفاء المصغّرات المخزنة سابقًا.`
    );
  } catch (err) {
    setStatus(`تعذّر تحديث ${ext}: ${err}`);
    await refreshStatus();
  }
}

elTogglePsd.addEventListener("change", () => handleToggle(".psd", elTogglePsd.checked));
elTogglePsb.addEventListener("change", () => handleToggle(".psb", elTogglePsb.checked));
elTogglePdf.addEventListener("change", () => handleToggle(".pdf", elTogglePdf.checked));
elToggleAi.addEventListener("change", () => handleToggle(".ai", elToggleAi.checked));

elBtnCache.addEventListener("click", () => {
  elModal.hidden = false;
});

elBtnConfirmNo.addEventListener("click", () => {
  elModal.hidden = true;
});

elBtnConfirmYes.addEventListener("click", async () => {
  elModal.hidden = true;
  elBtnCache.disabled = true;
  setStatus("جارٍ تحديث المصغّرات وإعادة تشغيل مستكشف الملفات...");
  try {
    const count = await invoke("clear_thumbnail_cache");
    setStatus(`تم التحديث بنجاح (مسح ${count} ملف مؤقت).`);
  } catch (err) {
    setStatus(`تعذّر التحديث: ${err}`);
  } finally {
    elBtnCache.disabled = false;
  }
});

async function renderPreview(path) {
  if (!path) return;
  elBtnPick.disabled = true;
  setStatus("جارٍ توليد المصغّر...");
  try {
    const r = await invoke("render_preview", { path, maxSize: 320 });
    elPreviewImg.src = `data:image/png;base64,${r.png_base64}`;
    elPreviewImg.hidden = false;
    elPreviewPlaceholder.hidden = true;
    elPreviewDesc.textContent = r.file_name;

    const parts = [r.format];
    if (r.page_count != null) {
      parts.push(`${r.page_count}p`);
      parts.push(`${r.orig_width}×${r.orig_height}pt`);
    } else {
      parts.push(`${r.orig_width}×${r.orig_height}px`);
      parts.push(r.color_mode);
    }
    if (r.used_embedded_thumb) {
      parts.push("8BIM fast");
    }
    parts.push(`${r.elapsed_ms}ms`);
    elPreviewMeta.textContent = parts.join(" • ");
    elPreviewMeta.hidden = false;
    setStatus("تم توليد المعاينة بنجاح.");
  } catch (err) {
    elPreviewImg.hidden = true;
    elPreviewMeta.hidden = true;
    elPreviewPlaceholder.hidden = false;
    elPreviewPlaceholder.textContent = "تعذّر عرض هذا الملف";
    setStatus(`خطأ في المعاينة: ${err}`);
  } finally {
    elBtnPick.disabled = false;
  }
}

elBtnPick.addEventListener("click", async () => {
  try {
    const path = await invoke("pick_preview_file");
    if (path) {
      await renderPreview(path);
    }
  } catch (err) {
    setStatus(`تعذّر فتح نافذة الملفات: ${err}`);
  }
});

listen("tauri://drag-enter", () => {
  if (!elMainView.hidden) elPreviewBox.classList.add("drag-over");
});

listen("tauri://drag-leave", () => {
  elPreviewBox.classList.remove("drag-over");
});

listen("tauri://drag-drop", async (event) => {
  elPreviewBox.classList.remove("drag-over");
  if (elMainView.hidden) return;
  const paths = event.payload && event.payload.paths;
  if (paths && paths.length > 0) {
    await renderPreview(paths[0]);
  }
});

listen("update-progress", (event) => {
  const { message } = event.payload;
  elUpdateText.textContent = message;
});

elBtnUpdateNow.addEventListener("click", async () => {
  if (!pendingUpdate) return;
  elBtnUpdateNow.disabled = true;
  elUpdateText.textContent = "جارٍ تجهيز التحديث...";
  try {
    await invoke("download_and_install_update", {
      downloadUrl: pendingUpdate.download_url,
      assetName: pendingUpdate.asset_name,
    });
  } catch (err) {
    elUpdateText.textContent = `تعذّر التحديث: ${err}`;
    elBtnUpdateNow.disabled = false;
  }
});

async function checkUpdates() {
  try {
    const info = await invoke("check_for_update");
    if (info) {
      pendingUpdate = info;
      elUpdateText.textContent = `يتوفر تحديث جديد v${info.latest_version} (الإصدار الحالي v${info.current_version})`;
      elUpdateBanner.hidden = false;
    }
  } catch {}
}

async function boot() {
  try {
    const uninstall = await invoke("is_uninstall_mode");
    if (uninstall) {
      elMainView.hidden = true;
      elUninstallView.hidden = false;
      document.title = "إلغاء تثبيت MickyView";
      return;
    }
  } catch {}
  refreshStatus();
  checkUpdates();
}

boot();
