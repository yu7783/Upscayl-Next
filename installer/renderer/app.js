/* Upscayl-Next installer UI */

const $ = (id) => document.getElementById(id);

const state = {
  lang: window.detectInstallerLanguage(navigator.language),
  release: null,
  releaseFailed: false,
  installDir: "",
  installing: false,
  doneHandled: false,
  installed: null,
  /** Translation keys on screen, so they can follow a language change. */
  progressTitle: "downloadTitle",
  progressSub: "downloadSub",
};

const tr = (key, vars) => window.translateInstaller(state.lang, key, vars);

const els = {
  panels: Array.from(document.querySelectorAll(".panel")),
  langSelect: $("lang-select"),
  releaseLink: $("release-link"),
  welcomeVersion: $("welcome-version"),
  installDir: $("install-dir"),
  browse: $("browse-btn"),
  desktopShortcut: $("desktop-shortcut"),
  startMenuShortcut: $("start-menu-shortcut"),
  installBackend: $("install-backend"),
  acceptLicense: $("accept-license"),
  install: $("install-btn"),
  licenseLink: $("license-link"),
  progressTitle: $("progress-title"),
  progressSub: $("progress-sub"),
  progressPercent: $("progress-percent"),
  progressMeta: $("progress-meta"),
  progressBar: $("progress-bar"),
  steps: Array.from(document.querySelectorAll(".steps li")),
  stepBackend: $("step-backend"),
  installLog: $("install-log"),
  finishMessage: $("finish-message"),
  finishDir: $("finish-dir"),
  finishBackend: $("finish-backend"),
  launch: $("launch-btn"),
  openFolder: $("open-folder-btn"),
  close2: $("close-win-btn-2"),
  errorBanner: $("error-banner"),
  errorText: $("error-text"),
  errorClose: $("error-close"),
  retry: $("retry-btn"),
  min: $("min-btn"),
  close: $("close-win-btn"),
};

/* The picture on the left: sharp below the line, a mosaic above it. */
const art = {
  canvas: $("art"),
  line: $("art-line"),
  image: new Image(),
  mosaic: document.createElement("canvas"),
  shown: 0.42,
  target: 0.42,
  frame: 0,
};
const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");

function drawArt() {
  const { width, height } = art.canvas;
  const context = art.canvas.getContext("2d");
  const edge = Math.round(height * (1 - art.shown));
  context.drawImage(art.image, 0, 0, width, height);
  if (edge > 0) {
    context.save();
    context.beginPath();
    context.rect(0, 0, width, edge);
    context.clip();
    context.imageSmoothingEnabled = false;
    context.drawImage(art.mosaic, 0, 0, width, height);
    context.restore();
  }
  art.line.style.transform = `translateY(${(edge / height) * art.canvas.clientHeight}px)`;
  art.line.hidden = edge <= 0 || edge >= height;
}

function setArt(amount) {
  art.target = Math.max(0, Math.min(1, amount));
  if (art.frame || !art.image.complete) return;
  const step = () => {
    const distance = art.target - art.shown;
    const arrived = reducedMotion.matches || Math.abs(distance) < 0.002;
    art.shown = arrived ? art.target : art.shown + distance * 0.09;
    drawArt();
    art.frame = arrived ? 0 : requestAnimationFrame(step);
  };
  art.frame = requestAnimationFrame(step);
}

art.image.addEventListener("load", () => {
  art.mosaic.width = 20;
  art.mosaic.height = 35;
  const context = art.mosaic.getContext("2d");
  context.imageSmoothingQuality = "high";
  context.drawImage(art.image, 0, 0, 20, 35);
  drawArt();
});
art.image.src = "../assets/hero.svg";

function applyLanguage(lang) {
  state.lang = window.INSTALLER_TRANSLATIONS[lang] ? lang : "en";
  document.documentElement.lang = tr("langCode");
  document.title = tr("setupTitle");
  els.langSelect.value = state.lang;
  els.langSelect.setAttribute("aria-label", tr("language"));

  document.querySelectorAll("[data-i18n]").forEach((node) => {
    node.textContent = tr(node.dataset.i18n);
  });
  els.min.setAttribute("aria-label", tr("winMin"));
  els.close.setAttribute("aria-label", tr("winClose"));
  els.errorClose.setAttribute("aria-label", tr("winClose"));

  renderRelease();
  renderProgressText();
  if (state.installed) renderFinish(state.installed);
}

function showError(message, canRetry = false) {
  els.errorText.textContent = message || tr("errGeneric");
  els.retry.hidden = !canRetry;
  els.errorBanner.hidden = false;
}

function hideError() {
  els.errorBanner.hidden = true;
}

function go(step) {
  els.panels.forEach((panel) => {
    panel.classList.toggle("active", panel.dataset.panel === step);
  });
}

function formatBytes(bytes) {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 MB";
  const units = ["B", "KB", "MB", "GB"];
  let value = bytes;
  let index = 0;
  while (value >= 1024 && index < units.length - 1) {
    value /= 1024;
    index += 1;
  }
  return `${value.toFixed(value >= 100 || index === 0 ? 0 : 1)} ${units[index]}`;
}

function formatSpeed(bytesPerSecond) {
  if (!Number.isFinite(bytesPerSecond) || bytesPerSecond <= 0) return "—";
  return `${formatBytes(bytesPerSecond)}/s`;
}

function formatEta(seconds) {
  if (!Number.isFinite(seconds) || seconds <= 0) return tr("etaSoon");
  if (seconds < 60) return tr("etaSec", { s: Math.ceil(seconds) });
  const minutes = Math.floor(seconds / 60);
  const rest = Math.ceil(seconds % 60);
  return tr("etaMinSec", { m: minutes, s: rest });
}

function appendLog(element, line) {
  if (!element || !line) return;
  element.textContent += `${line}\n`;
  const lines = element.textContent.split("\n");
  if (lines.length > 240) {
    element.textContent = lines.slice(-240).join("\n");
  }
  element.scrollTop = element.scrollHeight;
}

function renderProgressText() {
  els.progressTitle.textContent = tr(state.progressTitle);
  els.progressSub.textContent = tr(state.progressSub);
}

function setProgressText(title, sub) {
  if (state.progressTitle === title && state.progressSub === sub) return;
  state.progressTitle = title;
  state.progressSub = sub;
  renderProgressText();
}

function setStep(index) {
  els.steps.forEach((line, lineIndex) => {
    line.classList.toggle("active", lineIndex === index);
    line.classList.toggle("done", lineIndex < index);
  });
}

function resetProgress() {
  state.doneHandled = false;
  setProgressText("downloadTitle", "downloadSub");
  els.progressPercent.hidden = false;
  els.progressPercent.textContent = "0%";
  els.progressMeta.textContent = "";
  els.progressBar.classList.remove("busy");
  els.progressBar.setAttribute("aria-valuenow", "0");
  els.progressBar.firstElementChild.style.width = "";
  els.stepBackend.hidden = !els.installBackend.checked;
  els.installLog.textContent = "";
  setStep(0);
  setArt(0);
}

function renderRelease() {
  const { release } = state;
  if (!release) {
    els.welcomeVersion.textContent = tr(
      state.releaseFailed ? "welcomeLoadError" : "welcomeChecking",
    );
    return;
  }
  const date = release.publishedAt
    ? new Date(release.publishedAt).toLocaleDateString(tr("dateLocale"))
    : "";
  els.welcomeVersion.textContent = tr(
    date ? "welcomeLatestDate" : "welcomeLatest",
    { version: release.version, date },
  );
}

function updateInstallEnabled() {
  els.install.disabled =
    state.installing ||
    !state.release ||
    !els.acceptLicense.checked ||
    !state.installDir;
}

async function loadRelease() {
  hideError();
  state.releaseFailed = false;
  renderRelease();
  try {
    const result = await window.installer.getLatestRelease();
    if (!result.success) throw new Error(result.error);
    state.release = result.release;
  } catch (error) {
    state.releaseFailed = true;
    showError(tr("errReleaseManual", { message: error.message }), true);
  }
  renderRelease();
  updateInstallEnabled();
}

function failureText(result) {
  if (result.code === "APP_RUNNING") return tr("errAppRunning");
  return result.error || tr("errInstallFailed");
}

function fail(message) {
  if (state.doneHandled) return;
  state.doneHandled = true;
  state.installing = false;
  updateInstallEnabled();
  go("setup");
  setArt(0.42);
  showError(message);
}

async function startInstall() {
  if (state.installing || !state.release || !els.acceptLicense.checked) return;

  hideError();
  state.installing = true;
  updateInstallEnabled();
  resetProgress();
  go("progress");

  try {
    const result = await window.installer.startInstall({
      installDir: state.installDir,
      desktopShortcut: els.desktopShortcut.checked,
      startMenuShortcut: els.startMenuShortcut.checked,
      installBackend: els.installBackend.checked,
      acceptLicense: els.acceptLicense.checked,
      language: state.lang,
    });
    if (!result.success) fail(failureText(result));
  } catch (error) {
    fail(error.message || tr("errInstallFailed"));
  }
}

/** Step in the list, text and sharp part of the picture for each phase. */
const INSTALL_PHASES = {
  verify: [1, "phaseVerify", 0.86],
  extract: [1, "phaseExtract", 0.88],
  copy: [1, "phaseCopy", 0.91],
  shortcuts: [2, "phaseShortcuts", 0.94],
  uninstaller: [3, "phaseUninstaller", 0.96],
  backend: [4, "phaseBackend", 0.97],
};

function onProgress(progress) {
  if (!progress) return;

  if (progress.phase === "download") {
    const percent = Math.max(0, Math.min(100, progress.percent || 0));
    els.progressPercent.textContent = `${Math.round(percent)}%`;
    els.progressBar.firstElementChild.style.width = `${percent}%`;
    els.progressBar.setAttribute("aria-valuenow", String(Math.round(percent)));
    if (progress.total > 0) {
      const eta =
        progress.eta > 0
          ? tr("etaLeft", { eta: formatEta(progress.eta) })
          : tr("etaSoon");
      els.progressMeta.textContent = [
        `${formatBytes(progress.received)} / ${formatBytes(progress.total)}`,
        formatSpeed(progress.speed),
        eta,
      ].join("  ·  ");
    }
    setArt((percent / 100) * 0.85);
    return;
  }

  const phase = INSTALL_PHASES[progress.phase];
  if (!phase) return;
  const [step, text, sharp] = phase;
  setStep(step);
  setProgressText("installTitle", text);
  els.progressPercent.hidden = true;
  els.progressMeta.textContent = "";
  els.progressBar.firstElementChild.style.width = "";
  els.progressBar.removeAttribute("aria-valuenow");
  els.progressBar.classList.add("busy");
  setArt(sharp);
}

function renderFinish(result) {
  els.finishMessage.textContent = tr("finishReady", {
    version: result.version,
  });
  els.finishDir.textContent = result.installDir;
  els.finishBackend.hidden = !result.backend;
  if (result.backend) {
    els.finishBackend.textContent = result.backend.ok
      ? tr("finishBackendOk")
      : tr("finishBackendWarn", { message: result.backend.message });
  }
}

function onDone(result) {
  if (state.doneHandled) return;
  if (!result || !result.success) {
    fail(result ? failureText(result) : tr("errInstallRetry"));
    return;
  }
  state.doneHandled = true;
  state.installing = false;
  state.installed = result;
  renderFinish(result);
  go("finish");
  setArt(1);
  els.launch.focus();
}

els.langSelect.addEventListener("change", (event) => {
  applyLanguage(event.target.value);
});

els.releaseLink.addEventListener("click", () => {
  window.installer.openUrl(
    (state.release && state.release.htmlUrl) ||
      "https://github.com/yu7783/Upscayl-Next/releases/latest",
  );
});

els.licenseLink.addEventListener("click", () => {
  window.installer.openUrl(
    "https://github.com/yu7783/Upscayl-Next/blob/main/LICENSE",
  );
});

els.browse.addEventListener("click", async () => {
  const selected = await window.installer.selectFolder(state.installDir);
  if (selected) {
    state.installDir = selected;
    els.installDir.value = selected;
    updateInstallEnabled();
  }
});

els.acceptLicense.addEventListener("change", updateInstallEnabled);
els.install.addEventListener("click", startInstall);
els.retry.addEventListener("click", loadRelease);

els.launch.addEventListener("click", async () => {
  const result = await window.installer.launchApp(state.installed.installDir);
  if (!result.success) showError(result.error || tr("errLaunch"));
});

els.openFolder.addEventListener("click", async () => {
  const result = await window.installer.openFolder(state.installed.installDir);
  if (!result.success) showError(result.error || tr("errOpenFolder"));
});

els.close.addEventListener("click", () => window.installer.close());
els.close2.addEventListener("click", () => window.installer.close());
els.min.addEventListener("click", () => window.installer.minimize());
els.errorClose.addEventListener("click", hideError);

window.installer.onProgress(onProgress);
window.installer.onLog((line) => appendLog(els.installLog, line));
window.installer.onDone(onDone);

async function init() {
  applyLanguage(state.lang);
  const loading = loadRelease();
  try {
    const defaults = await window.installer.getDefaults();
    state.installDir = defaults.defaultInstallDir;
    els.installDir.value = defaults.defaultInstallDir;
  } catch {
    showError(tr("errInit"));
  }
  updateInstallEnabled();
  await loading;
}

init();
