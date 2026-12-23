/* Multi-language dictionary for Upscayl-Next Installer */

const INSTALLER_LANGUAGES = [
  { code: "ja", nativeName: "日本語", englishName: "Japanese", badge: "JP" },
  { code: "en", nativeName: "English", englishName: "English", badge: "EN" },
  {
    code: "zh",
    nativeName: "简体中文",
    englishName: "Chinese (Simplified)",
    badge: "ZH",
  },
  { code: "ko", nativeName: "한국어", englishName: "Korean", badge: "KO" },
];

const INSTALLER_TRANSLATIONS = {
  ja: {
    langCode: "ja",
    dateLocale: "ja-JP",
    winMin: "最小化",
    winClose: "閉じる",
    welcomeLede: "画像と動画をAIで高画質にするアプリです。",
    welcomeChecking: "最新リリースを確認しています…",
    welcomeLatest: "最新版 v{version}",
    welcomeLatestDate: "最新版 v{version} · {date}",
    welcomeLoadError:
      "最新リリースを取得できませんでした。接続を確認してください。",
    welcomeReleaseNotes: "リリースノート",
    optionsInstallDir: "インストール先",
    optionsBrowse: "変更",
    optionsDesktopTitle: "デスクトップにショートカットを作成",
    optionsStartMenuTitle: "スタートメニューに追加",
    optionsBackendTitle: "AIバックエンドと顔修復も入れる",
    optionsBackendDesc:
      "HAT / DAT / SUPIR モデルと顔修復（GFPGAN）用です。Python 3.10/3.11 と空き容量 約8GB（NVIDIA GPU 以外は約3GB）が必要です。後からも追加できます。",
    optionsLicenseTitle: "ライセンス（AGPL-3.0）とクレジットに同意する",
    optionsLicenseDesc: "同梱モデルには非商用のものがあります。",
    optionsLicenseLink: "内容を見る",
    optionsInstall: "インストール",
    downloadTitle: "ダウンロードしています",
    downloadSub: "GitHub から最新のポータブル版を取得します。",
    logSummary: "詳細ログ",
    installTitle: "インストールしています",
    installLineFiles: "アプリケーションファイル",
    installLineShortcuts: "ショートカット",
    installLineUninstaller: "アンインストーラー",
    installLineBackend: "AIバックエンドと顔修復",
    phaseVerify: "ダウンロードを検証しています…",
    phaseExtract: "アプリケーションファイルを展開しています…",
    phaseCopy: "Upscayl-Next をインストールしています…",
    phaseShortcuts: "ショートカットを作成しています…",
    phaseUninstaller: "アンインストーラーを登録しています…",
    phaseBackend: "AIバックエンドを入れています。数分かかることがあります…",
    finishTitle: "インストールが完了しました",
    finishReady: "Upscayl-Next v{version} の準備ができました。",
    finishBackendOk: "AIバックエンド: インストール済み",
    finishBackendWarn: "AIバックエンド: 未完了（{message}）",
    finishLaunch: "Upscayl-Next を起動",
    finishOpenFolder: "フォルダを開く",
    finishClose: "閉じる",
    etaSoon: "まもなく",
    etaSec: "{s} 秒",
    etaMinSec: "{m} 分 {s} 秒",
    errGeneric: "処理に失敗しました。",
    errInit: "インストーラーの初期化に失敗しました。",
    errReleaseManual:
      "{message} GitHub のリリースページから手動でダウンロードすることもできます。",
    errInstallFailed: "インストールに失敗しました。",
    errAppRunning:
      "Upscayl-Next またはそのツールが実行中です。終了してから、もう一度お試しください。",
    errInstallRetry:
      "インストールに失敗しました。ネットワーク接続を確認して再試行してください。",
    errLaunch: "Upscayl-Next を起動できませんでした。",
    errOpenFolder: "フォルダを開けませんでした。",
    language: "言語",
    setupTitle: "Upscayl-Next をインストール",
    retry: "再試行",
    installLineDownload: "ダウンロード",
    etaLeft: "残り {eta}",
  },
  en: {
    langCode: "en",
    dateLocale: "en-US",
    winMin: "Minimize",
    winClose: "Close",
    welcomeLede: "Upscale images and videos with AI on your own PC.",
    welcomeChecking: "Checking latest release…",
    welcomeLatest: "Latest v{version}",
    welcomeLatestDate: "Latest v{version} · {date}",
    welcomeLoadError:
      "Could not fetch the latest release. Please check your internet connection.",
    welcomeReleaseNotes: "Release Notes",
    optionsInstallDir: "Install Location",
    optionsBrowse: "Browse",
    optionsDesktopTitle: "Create a desktop shortcut",
    optionsStartMenuTitle: "Add to the Start menu",
    optionsBackendTitle: "Include the AI backend and face restoration",
    optionsBackendDesc:
      "For HAT / DAT / SUPIR models and GFPGAN. Needs Python 3.10/3.11 and about 8 GB of space (3 GB without an NVIDIA GPU). You can add it later.",
    optionsLicenseTitle: "I accept the license (AGPL-3.0) and credits",
    optionsLicenseDesc: "Some bundled models are for non-commercial use.",
    optionsLicenseLink: "Read them",
    optionsInstall: "Install",
    downloadTitle: "Downloading",
    downloadSub: "Fetching the latest portable package from GitHub.",
    logSummary: "Detailed Log",
    installTitle: "Installing",
    installLineFiles: "Application files",
    installLineShortcuts: "Shortcuts",
    installLineUninstaller: "Uninstaller",
    installLineBackend: "AI backend and face restoration",
    phaseVerify: "Verifying download integrity…",
    phaseExtract: "Extracting application files…",
    phaseCopy: "Installing Upscayl-Next…",
    phaseShortcuts: "Creating shortcuts…",
    phaseUninstaller: "Registering uninstaller…",
    phaseBackend: "Adding the AI backend. This can take several minutes…",
    finishTitle: "Upscayl-Next is installed",
    finishReady: "Upscayl-Next v{version} is ready to launch.",
    finishBackendOk: "AI Backend: Installed",
    finishBackendWarn: "AI Backend: Incomplete ({message})",
    finishLaunch: "Launch Upscayl-Next",
    finishOpenFolder: "Open Folder",
    finishClose: "Close",
    etaSoon: "Almost done",
    etaSec: "{s}s",
    etaMinSec: "{m}m {s}s",
    errGeneric: "An error occurred.",
    errInit: "Failed to initialize the installer.",
    errReleaseManual:
      "{message} You can also download manually from the GitHub Releases page.",
    errInstallFailed: "Installation failed.",
    errAppRunning: "Upscayl-Next or one of its tools is running. Close it and try again.",
    errInstallRetry:
      "Installation failed. Please check your network connection and try again.",
    errLaunch: "Could not launch Upscayl-Next.",
    errOpenFolder: "Could not open the installation folder.",
    language: "Language",
    setupTitle: "Install Upscayl-Next",
    retry: "Try again",
    installLineDownload: "Download",
    etaLeft: "{eta} left",
  },
  zh: {
    langCode: "zh-CN",
    dateLocale: "zh-CN",
    winMin: "最小化",
    winClose: "关闭",
    welcomeLede: "用 AI 提升图片和视频画质的应用。",
    welcomeChecking: "正在检查最新版本…",
    welcomeLatest: "最新版本 v{version}",
    welcomeLatestDate: "最新版本 v{version} · {date}",
    welcomeLoadError: "无法获取最新版本，请检查网络连接。",
    welcomeReleaseNotes: "更新日志",
    optionsInstallDir: "安装位置",
    optionsBrowse: "浏览",
    optionsDesktopTitle: "创建桌面快捷方式",
    optionsStartMenuTitle: "添加到开始菜单",
    optionsBackendTitle: "同时安装 AI 后端与人脸修复",
    optionsBackendDesc:
      "用于 HAT / DAT / SUPIR 模型和 GFPGAN。需要 Python 3.10/3.11 和约 8GB 可用空间（非 NVIDIA GPU 约 3GB）。也可以稍后添加。",
    optionsLicenseTitle: "我同意许可证（AGPL-3.0）与鸣谢",
    optionsLicenseDesc: "部分内置模型仅限非商业用途。",
    optionsLicenseLink: "查看内容",
    optionsInstall: "开始安装",
    downloadTitle: "正在下载",
    downloadSub: "正在从 GitHub 获取最新便携版。",
    logSummary: "详细日志",
    installTitle: "正在安装",
    installLineFiles: "应用程序文件",
    installLineShortcuts: "快捷方式",
    installLineUninstaller: "卸载程序",
    installLineBackend: "AI 后端与人脸修复",
    phaseVerify: "正在校验下载文件…",
    phaseExtract: "正在解压应用程序文件…",
    phaseCopy: "正在安装 Upscayl-Next…",
    phaseShortcuts: "正在创建快捷方式…",
    phaseUninstaller: "正在注册卸载程序…",
    phaseBackend: "正在安装 AI 后端，可能需要几分钟…",
    finishTitle: "安装完成",
    finishReady: "Upscayl-Next v{version} 已准备就绪。",
    finishBackendOk: "AI 后端: 已安装",
    finishBackendWarn: "AI 后端: 未完成（{message}）",
    finishLaunch: "启动 Upscayl-Next",
    finishOpenFolder: "打开文件夹",
    finishClose: "关闭",
    etaSoon: "即将完成",
    etaSec: "{s} 秒",
    etaMinSec: "{m} 分 {s} 秒",
    errGeneric: "操作失败。",
    errInit: "安装程序初始化失败。",
    errReleaseManual: "{message} 您也可以前往 GitHub Releases 页面手动下载。",
    errInstallFailed: "安装失败。",
    errAppRunning: "Upscayl-Next 或其工具正在运行。请关闭后重试。",
    errInstallRetry: "安装失败，请检查网络连接后重试。",
    errLaunch: "无法启动 Upscayl-Next。",
    errOpenFolder: "无法打开安装目录。",
    language: "语言",
    setupTitle: "安装 Upscayl-Next",
    retry: "重试",
    installLineDownload: "下载",
    etaLeft: "剩余 {eta}",
  },
  ko: {
    langCode: "ko",
    dateLocale: "ko-KR",
    winMin: "최소화",
    winClose: "닫기",
    welcomeLede: "AI로 이미지와 동영상의 화질을 높이는 앱입니다.",
    welcomeChecking: "최신 릴리스를 확인하는 중…",
    welcomeLatest: "최신 버전 v{version}",
    welcomeLatestDate: "최신 버전 v{version} · {date}",
    welcomeLoadError:
      "최신 릴리스를 가져오지 못했습니다. 네트워크 연결을 확인하세요.",
    welcomeReleaseNotes: "릴리스 노트",
    optionsInstallDir: "설치 위치",
    optionsBrowse: "변경",
    optionsDesktopTitle: "바탕 화면에 바로가기 만들기",
    optionsStartMenuTitle: "시작 메뉴에 추가",
    optionsBackendTitle: "AI 백엔드와 얼굴 복원도 설치",
    optionsBackendDesc:
      "HAT / DAT / SUPIR 모델과 GFPGAN용입니다. Python 3.10/3.11과 약 8GB의 여유 공간(NVIDIA GPU가 아니면 약 3GB)이 필요합니다. 나중에 추가할 수도 있습니다.",
    optionsLicenseTitle: "라이선스(AGPL-3.0)와 크레딧에 동의합니다",
    optionsLicenseDesc: "일부 기본 모델은 비상업용입니다.",
    optionsLicenseLink: "내용 보기",
    optionsInstall: "설치",
    downloadTitle: "다운로드하는 중",
    downloadSub: "GitHub에서 최신 포터블 패키지를 가져옵니다.",
    logSummary: "상세 로그",
    installTitle: "설치하는 중",
    installLineFiles: "애플리케이션 파일",
    installLineShortcuts: "바로가기",
    installLineUninstaller: "제거 프로그램",
    installLineBackend: "AI 백엔드와 얼굴 복원",
    phaseVerify: "다운로드 무결성을 검증하는 중…",
    phaseExtract: "애플리케이션 파일 압축을 해제하는 중…",
    phaseCopy: "Upscayl-Next를 설치하는 중…",
    phaseShortcuts: "바로가기를 생성하는 중…",
    phaseUninstaller: "제거 프로그램을 등록하는 중…",
    phaseBackend: "AI 백엔드를 설치하는 중입니다. 몇 분 걸릴 수 있습니다…",
    finishTitle: "설치가 완료되었습니다",
    finishReady: "Upscayl-Next v{version} 사용 준비가 완료되었습니다.",
    finishBackendOk: "AI 백엔드: 설치됨",
    finishBackendWarn: "AI 백엔드: 미완료 ({message})",
    finishLaunch: "Upscayl-Next 실행",
    finishOpenFolder: "폴더 열기",
    finishClose: "닫기",
    etaSoon: "곧 완료",
    etaSec: "{s}초",
    etaMinSec: "{m}분 {s}초",
    errGeneric: "처리 중 오류가 발생했습니다.",
    errInit: "설치 프로그램 초기화에 실패했습니다.",
    errReleaseManual:
      "{message} GitHub 릴리스 페이지에서 직접 다운로드할 수도 있습니다.",
    errInstallFailed: "설치에 실패했습니다.",
    errAppRunning: "Upscayl-Next 또는 해당 도구가 실행 중입니다. 종료한 후 다시 시도하세요.",
    errInstallRetry:
      "설치에 실패했습니다. 네트워크 연결을 확인하고 다시 시도하세요.",
    errLaunch: "Upscayl-Next를 실행하지 못했습니다.",
    errOpenFolder: "설치 폴더를 열지 못했습니다.",
    language: "언어",
    setupTitle: "Upscayl-Next 설치",
    retry: "다시 시도",
    installLineDownload: "다운로드",
    etaLeft: "{eta} 남음",
  },
};

function detectInstallerLanguage(rawLocale) {
  const lower = String(rawLocale || "").toLowerCase();
  if (lower.startsWith("ja")) return "ja";
  if (lower.startsWith("zh")) return "zh";
  if (lower.startsWith("ko")) return "ko";
  if (lower.startsWith("en")) return "en";
  return "en";
}

function translateInstaller(lang, key, vars) {
  const dict = INSTALLER_TRANSLATIONS[lang] || INSTALLER_TRANSLATIONS.en;
  let text = dict[key];
  if (text === undefined) {
    text = INSTALLER_TRANSLATIONS.en[key] ?? key;
  }
  if (vars && typeof text === "string") {
    for (const [k, v] of Object.entries(vars)) {
      text = text.replace(new RegExp(`\\{${k}\\}`, "g"), String(v));
    }
  }
  return text;
}

if (typeof window !== "undefined") {
  window.INSTALLER_LANGUAGES = INSTALLER_LANGUAGES;
  window.INSTALLER_TRANSLATIONS = INSTALLER_TRANSLATIONS;
  window.detectInstallerLanguage = detectInstallerLanguage;
  window.translateInstaller = translateInstaller;
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = {
    INSTALLER_LANGUAGES,
    INSTALLER_TRANSLATIONS,
    detectInstallerLanguage,
    translateInstaller,
  };
}
