(() => {
  'use strict';

  const get = selector => document.querySelector(selector);
  const all = selector => [...document.querySelectorAll(selector)];
  const navigation = get('#navigation');
  const burger = get('.burger');
  const language = get('.language');
  const tabs = all('.tabs a');
  const panels = tabs.map(tab => get(tab.hash));
  const dialog = get('dialog');
  const viewer = get('.viewer');
  const preview = viewer.querySelector('img');
  const { tag, channel } = document.body.dataset;
  const releases = 'https://github.com/Arcueid77/CopilotBYOKManager/releases';
  const key = 'copilot-byok-manager.site.language';
  let selected = 0;
  let zoom = 1;
  let chinese = false;

  function preference() {
    const query = new URL(location.href).searchParams.get('lang');
    if (['en', 'zh'].includes(query)) return query;
    try {
      const saved = localStorage.getItem(key);
      if (['en', 'zh'].includes(saved)) return saved;
    } catch { /* Storage may be disabled. */ }
    return 'auto';
  }

  let mode = preference();
  const translate = (english, zh) => chinese ? zh : english;

  // Only text and accessible names are translated. Keep focus, open questions and the selected tab.
  const localized = [];
  for (const [attribute, field] of [['data-zh', null], ['data-label', 'aria-label'], ['data-alt', 'alt']]) {
    for (const element of all('[' + attribute + ']')) {
      const english = field ? element.getAttribute(field) : element.textContent;
      const zh = element.getAttribute(attribute);
      localized.push(() => {
        if (field) element.setAttribute(field, translate(english, zh));
        else element.textContent = translate(english, zh);
      });
    }
  }
  const englishTitle = document.title;
  const description = get('meta[name="description"]');
  const englishDescription = description.content;

  function renderLanguage() {
    chinese = mode === 'zh' || (mode === 'auto' && /^zh(?:-|$)/i.test(navigator.language));
    document.documentElement.lang = chinese ? 'zh-CN' : 'en';
    document.title = translate(englishTitle, 'CopilotBYOKManager — 一次配置，四个 GitHub Copilot 客户端共用');
    description.content = translate(englishDescription, '在本地管理自己的 API 密钥、供应商和模型，一次配置即可用于 VS Code、JetBrains、Copilot CLI 和 Copilot App。支持 Windows、macOS 和 Linux。');
    for (const render of localized) render();
    for (const choice of all('[data-language]')) {
      choice.setAttribute('aria-pressed', choice.dataset.language === mode);
    }
    for (const link of all('[data-guide]')) {
      link.href = 'https://github.com/Arcueid77/CopilotBYOKManager/blob/main/docs/' + translate('user-guide.md', 'user-guide.zh-CN.md');
    }
    for (const panel of panels) {
      const path = 'site/' + panel.id + translate('-en.webp', '-zh.webp');
      panel.querySelector('a').href = path;
    }
    loadScreenshot();
    get('.command span').textContent = '';
    showRelease();
  }

  function changeLanguage(choice) {
    const anchor = [...all('main section, .clients, details[open]')].reverse()
      .find(el => !el.closest('header') && el.getBoundingClientRect().top < innerHeight / 2);
    const before = anchor?.getBoundingClientRect().top;
    mode = choice;
    const url = new URL(location.href);
    url.searchParams.delete('lang');
    try {
      if (mode === 'auto') localStorage.removeItem(key);
      else localStorage.setItem(key, mode);
    } catch {
      if (mode !== 'auto') url.searchParams.set('lang', mode);
    }
    if (url.href !== location.href) history.replaceState(null, '', url);
    renderLanguage();
    language.open = false;
    language.querySelector('summary').focus({ preventScroll: true });
    if (anchor) window.scrollBy({ top: anchor.getBoundingClientRect().top - before, behavior: 'instant' });
  }

  function menu(open) {
    navigation.classList.toggle('open', open);
    burger.setAttribute('aria-expanded', open);
    if (open) {
      language.open = false;
      navigation.querySelector('a').focus({ preventScroll: true });
    }
  }

  for (const button of all('[data-language]')) {
    button.addEventListener('click', () => changeLanguage(button.dataset.language));
  }
  burger.addEventListener('click', () => menu(!navigation.classList.contains('open')));
  document.addEventListener('click', event => {
    if (!language.contains(event.target)) language.open = false;
    if (!burger.contains(event.target)) menu(false);
  });
  document.addEventListener('focusin', event => {
    if (!language.contains(event.target)) language.open = false;
    if (!burger.contains(event.target) && !navigation.contains(event.target)) menu(false);
  });
  document.addEventListener('keydown', event => {
    if (event.key !== 'Escape') return;
    if (language.open) {
      language.open = false;
      language.querySelector('summary').focus();
    } else if (navigation.classList.contains('open')) {
      menu(false);
      burger.focus();
    }
  });

  // The Pages build supplies a public tag only after checking all assets. Source previews link to Releases.
  const primary = get('#main-download');
  const desktop = primary.cloneNode(true);
  desktop.id = 'direct-download';
  desktop.hidden = true;
  primary.before(desktop);
  function showRelease() {
    if (!/^v\d+\.\d+\.\d+$/.test(tag)) return;
    for (const link of all('[data-release]')) link.href = releases + '/tag/' + tag;
    for (const label of all('[data-version]')) label.textContent = tag;
    for (const label of all('[data-channel-text]')) {
      label.textContent = channel === 'stable' ? translate('Stable', '正式版') : translate('Pre-release', '预发布版');
    }
    const deb = get('#linux [data-package]').href.split('/').pop();
    get('.command code').textContent = 'sudo apt install ./' + deb;
    get('.command').hidden = false;
    get('.command-hint').hidden = false;
    const platform = navigator.userAgentData?.platform || navigator.platform;
    if (/Android|iPhone|iPad|Mobile/i.test(navigator.userAgent) || navigator.maxTouchPoints > 1 && /Mac/.test(platform)) return;
    const os = /^Win/.test(platform) ? 'windows' : /^Mac/.test(platform) ? 'mac' : /^Linux( x86_64)?$/.test(platform) ? 'linux' : '';
    if (os) {
      desktop.hidden = false;
      desktop.href = get('#' + os + ' [data-package]').href;
      const name = get('#' + os + ' h3').textContent;
      get('.other').hidden = false;
      desktop.querySelector('span').textContent = translate('Download for ' + name, '下载 ' + name + ' 版');
      const builds = { windows: translate('x64 Setup', 'x64 安装版'), mac: 'Universal DMG', linux: 'x64 DEB' };
      desktop.title = name + ' ' + builds[os];
      desktop.setAttribute('aria-label', desktop.textContent.trim() + ' ' + builds[os]);
      desktop.querySelector('use').setAttribute('href', 'site/symbols.svg#' + (os === 'linux' ? 'download' : os));
    }
  }

  let copyTimer;
  get('#copy').addEventListener('click', async () => {
    const code = get('.command code');
    const status = get('.command span');
    clearTimeout(copyTimer);
    try {
      await navigator.clipboard.writeText(code.textContent);
      status.textContent = translate('Command copied', '命令已复制');
    } catch {
      const selection = window.getSelection();
      selection.selectAllChildren(code);
      status.textContent = translate('Select and copy the command', '请选择并复制命令');
    }
    copyTimer = setTimeout(() => { status.textContent = ''; }, 3000);
  });

  function loadScreenshot() {
    const shot = panels[selected].querySelector('.shot');
    const image = shot.querySelector('img');
    if (image.src !== shot.href) image.src = shot.href;
  }

  function selectTab(index, focus = false) {
    selected = (index + tabs.length) % tabs.length;
    tabs.forEach((tab, i) => {
      tab.setAttribute('aria-selected', i === selected);
      tab.tabIndex = i === selected ? 0 : -1;
      panels[i].hidden = i !== selected;
    });
    if (focus) {
      loadScreenshot();
      tabs[selected].focus({ preventScroll: true });
    }
  }

  const list = get('.tabs');
  list.setAttribute('role', 'tablist');
  const stacked = matchMedia('(max-width: 760px)');
  const direction = () => list.setAttribute('aria-orientation', stacked.matches ? 'horizontal' : 'vertical');
  direction();
  stacked.addEventListener('change', direction);
  tabs.forEach((tab, i) => {
    tab.id = 'tab-' + panels[i].id;
    tab.setAttribute('role', 'tab');
    tab.setAttribute('aria-controls', panels[i].id);
    panels[i].setAttribute('role', 'tabpanel');
    panels[i].setAttribute('aria-labelledby', tab.id);
    tab.addEventListener('click', event => {
      event.preventDefault();
      selectTab(i, true);
    });
    tab.addEventListener('keydown', event => {
      const index = { ArrowDown: i + 1, ArrowRight: i + 1, ArrowUp: i - 1, ArrowLeft: i - 1,
        Home: 0, End: tabs.length - 1, ' ': i }[event.key];
      if (typeof index !== 'number') return;
      event.preventDefault();
      selectTab(index, true);
    });
  });
  selectTab(Math.max(0, tabs.findIndex(tab => tab.hash === location.hash)));

  // The browser handles pinch zoom. The controls also work with a keyboard or a single finger.
  function setZoom(level) {
    const previous = zoom;
    zoom = Math.max(1, Math.min(4, level));
    const ratio = zoom / previous;
    // Keep the start of each dialog in view when enlarging a desktop screenshot on a phone.
    const origin = { overview: .21, providers: .41, publish: .27, presets: .15, transfer: .15 }[panels[selected].id];
    const width = viewer.clientWidth;
    const left = previous === 1 ? Math.min(width * (zoom - 1) / 2, origin * width * zoom)
      : viewer.scrollLeft * ratio;
    const top = (viewer.scrollTop + viewer.clientHeight / 2) * ratio;
    preview.style.width = zoom * 100 + '%';
    viewer.classList.toggle('large', zoom > 1);
    viewer.scrollTo(left, top - viewer.clientHeight / 2);
    get('#smaller').disabled = zoom === 1;
    get('#larger').disabled = zoom === 4;
  }
  for (const shot of all('.shot')) {
    shot.addEventListener('click', event => {
      if (!dialog.showModal || event.ctrlKey || event.metaKey || event.shiftKey) return;
      event.preventDefault();
      preview.src = shot.href;
      preview.alt = shot.querySelector('img').alt;
      get('#preview-title').textContent = tabs[selected].textContent;
      dialog.showModal();
      setZoom(1);
      if (innerWidth < 650) setZoom(2);
    });
  }
  get('#smaller').addEventListener('click', () => setZoom(zoom - 1));
  get('#larger').addEventListener('click', () => setZoom(zoom + 1));
  preview.addEventListener('click', () => setZoom(zoom > 1 ? 1 : 2));
  get('#dismiss').addEventListener('click', () => dialog.close());
  dialog.addEventListener('click', event => { if (event.target === dialog) dialog.close(); });
  dialog.addEventListener('close', () => panels[selected].querySelector('a').focus({ preventScroll: true }));

  renderLanguage();
  document.body.classList.add('ready');
})();
