const root = document.documentElement;
const repo = 'https://github.com/MingChous-jpg/Grok-GUI';
const systemTheme = matchMedia('(prefers-color-scheme: light)');
const languageButton = document.querySelector('#language');
const themeButton = document.querySelector('#theme');
const workspace = document.querySelector('#workspace');
const previewLink = document.querySelector('#preview-link');
const previewButtons = [...document.querySelectorAll('[data-preview]')];
const releaseVersion = document.querySelector('#release-version');
const themeKey = 'grok-desktop-theme';
const languageKey = 'grok-desktop-lang';
const translations = [...document.querySelectorAll('[data-zh], [data-zh-label]')].map(element => ({
  element,
  english: element.textContent,
  englishLabel: element.getAttribute('aria-label'),
}));
const pageUrl = new URL(location.href);
let language = pageUrl.searchParams.get('lang');
let releaseTag = '';
let preview = 'dark';
let previewSelected = false;

function getPreference(key) {
  try { return localStorage.getItem(key); } catch { return null; }
}

function setPreference(key, value) {
  try { localStorage.setItem(key, value); } catch { /* The site also works without storage. */ }
}

function showPreview(theme) {
  preview = theme;
  const image = `assets/screenshots/workspace-${theme}.webp`;
  workspace.setAttribute('src', image);
  previewLink.setAttribute('href', image);
  workspace.alt = language === 'zh'
    ? `Grok GUI ${theme === 'light' ? '浅色' : '深色'}工作区，包含项目侧栏、全局搜索和对话输入框`
    : `Grok GUI’s ${theme} workspace with project sidebar, global search, and chat composer`;
  for (const button of previewButtons) {
    button.setAttribute('aria-pressed', String(button.dataset.preview === theme));
  }
}

function showLanguage(next) {
  language = next;
  const chinese = language === 'zh';
  root.lang = chinese ? 'zh-CN' : 'en';
  document.title = chinese ? 'Grok GUI · Grok Build 桌面客户端' : 'Grok GUI · Desktop client for Grok Build';
  for (const { element, english, englishLabel } of translations) {
    if (element.dataset.zh) element.textContent = chinese ? element.dataset.zh : english;
    if (element.dataset.zhLabel) element.setAttribute('aria-label', chinese ? element.dataset.zhLabel : englishLabel);
  }
  if (releaseTag) releaseVersion.textContent = releaseTag;
  languageButton.textContent = chinese ? 'EN' : '中';
  languageButton.lang = chinese ? 'en' : 'zh-CN';
  languageButton.setAttribute('aria-label', chinese ? 'Switch to English' : '切换至简体中文');
  for (const link of document.querySelectorAll('[data-readme]')) {
    link.href = chinese ? `${repo}/blob/main/docs/zh/README.md` : `${repo}#readme`;
  }
  showPreview(preview);
}

function updateThemeControl() {
  const theme = root.dataset.theme || (systemTheme.matches ? 'light' : 'dark');
  themeButton.setAttribute('aria-pressed', String(theme === 'light'));
  if (!previewSelected) showPreview(theme);
}

const savedTheme = getPreference(themeKey);
if (savedTheme === 'light' || savedTheme === 'dark') root.dataset.theme = savedTheme;
if (language !== 'en' && language !== 'zh') language = getPreference(languageKey);
if (language !== 'en' && language !== 'zh') language = /^zh\b/i.test(navigator.language) ? 'zh' : 'en';
showLanguage(language);
updateThemeControl();

languageButton.hidden = false;
themeButton.hidden = false;
document.querySelector('.preview-selector').hidden = false;
languageButton.addEventListener('click', () => {
  showLanguage(language === 'zh' ? 'en' : 'zh');
  setPreference(languageKey, language);
  pageUrl.searchParams.set('lang', language);
  pageUrl.hash = location.hash;
  history.replaceState(null, '', pageUrl);
});
themeButton.addEventListener('click', () => {
  root.dataset.theme = themeButton.getAttribute('aria-pressed') === 'true' ? 'dark' : 'light';
  setPreference(themeKey, root.dataset.theme);
  updateThemeControl();
});
systemTheme.addEventListener('change', updateThemeControl);
for (const button of previewButtons) {
  button.addEventListener('click', () => {
    previewSelected = true;
    showPreview(button.dataset.preview);
  });
}

async function linkReleaseAssets() {
  const response = await fetch('https://api.github.com/repos/MingChous-jpg/Grok-GUI/releases/latest', {
    signal: AbortSignal.timeout(4500),
  });
  if (!response.ok) return;
  const release = await response.json();
  const version = /^v(\d+\.\d+\.\d+)$/.exec(release.tag_name);
  if (!version || !Array.isArray(release.assets)) return;

  releaseTag = version[0];
  releaseVersion.textContent = releaseTag;
  const suffix = `${version[1]}-windows-x64.exe`;
  const assets = {
    setup: `GrokDesktop-Setup-${suffix}`,
    portable: `GrokDesktop-${suffix}`,
    mac: `GrokDesktop-${version[1]}-macos-aarch64`,
  };
  for (const link of document.querySelectorAll('[data-asset]')) {
    const name = assets[link.dataset.asset];
    if (release.assets.some(asset => asset.name === name)) {
      link.href = `${repo}/releases/download/${releaseTag}/${name}`;
    }
  }
}

linkReleaseAssets().catch(() => { /* Keep the GitHub Releases links available offline. */ });
