const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const elVersion = document.getElementById("version-tag");
const elInstallPath = document.getElementById("install-path");
const elOptDesktop = document.getElementById("opt-desktop");
const elOptLaunch = document.getElementById("opt-launch");
const elErrorBox = document.getElementById("error-box");
const elStepReady = document.getElementById("step-ready");
const elStepProgress = document.getElementById("step-progress");
const elStepDone = document.getElementById("step-done");
const elProgressMsg = document.getElementById("progress-msg");
const elProgressFill = document.getElementById("progress-fill");
const elProgressPct = document.getElementById("progress-pct");

const elBtnInstall = document.getElementById("btn-install");
const elBtnCancel = document.getElementById("btn-cancel");
const elBtnFinish = document.getElementById("btn-finish");

async function init() {
  try {
    const info = await invoke("get_installer_info");
    elVersion.textContent = `v${info.version}`;
    elInstallPath.textContent = info.install_dir;
    if (info.is_upgrade) {
      elBtnInstall.textContent = "تحديث الآن";
      const titleEl = elStepReady.querySelector(".title");
      const descEl = elStepReady.querySelector(".desc");
      if (titleEl) titleEl.textContent = "تحديث MickyView إلى أحدث إصدار";
      if (descEl) descEl.textContent = "تم اكتشاف إصدار سابق — سيتم حذف الملفات القديمة وتثبيت الإصدار الجديد بنظافة تامة.";
    }
  } catch (err) {
    elInstallPath.textContent = "C:\\Program Files\\MickyView";
  }
}

listen("install-progress", (event) => {
  const { percent, message } = event.payload;
  elProgressFill.style.width = `${percent}%`;
  elProgressPct.textContent = `${percent}%`;
  elProgressMsg.textContent = message;
});

elBtnCancel.addEventListener("click", () => {
  invoke("close_installer");
});

elBtnInstall.addEventListener("click", async () => {
  elErrorBox.hidden = true;
  elStepReady.hidden = true;
  elStepProgress.hidden = false;

  try {
    await invoke("run_installation", { desktopShortcut: elOptDesktop.checked });
    elStepProgress.hidden = true;
    elStepDone.hidden = false;
  } catch (err) {
    elStepProgress.hidden = true;
    elStepReady.hidden = false;
    elErrorBox.textContent = `حدث خطأ أثناء التثبيت: ${err}`;
    elErrorBox.hidden = false;
  }
});

elBtnFinish.addEventListener("click", () => {
  invoke("launch_manager_and_exit", { launch: elOptLaunch.checked });
});

init();
