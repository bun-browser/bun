(() => {
  'use strict';

  // Единственное место, где задаётся адрес установщика для всех кнопок [data-download].
  // Установщик Bun 1.0.0 из GitHub-релиза организации bun-browser.
  const DOWNLOAD_URL = 'https://github.com/bun-browser/bun/releases/download/v1.0.0/BunSetup-1.0.0.exe';

  const root = document.documentElement;
  const $ = (sel, ctx = document) => ctx.querySelector(sel);
  const $$ = (sel, ctx = document) => Array.from(ctx.querySelectorAll(sel));
  const motionQuery = window.matchMedia('(prefers-reduced-motion: reduce)');
  const reduced = () => motionQuery.matches;
  const clamp = (v, min, max) => Math.min(Math.max(v, min), max);

  root.classList.add('js');
  $$('[data-download]').forEach((a) => a.setAttribute('href', DOWNLOAD_URL));

  /* ---------- Инерционный скролл (только колесо мыши) ---------- */
  (() => {
    const TAU = 95;
    const NOTCH_MIN = 40;
    let current = 0;
    let target = 0;
    let raf = 0;
    let last = 0;
    let lastSet = 0;
    let padUntil = 0;

    const maxScroll = () => {
      const el = document.scrollingElement || root;
      return Math.max(0, el.scrollHeight - window.innerHeight);
    };
    const sync = () => { current = target = window.scrollY; };
    const stop = () => { if (raf) cancelAnimationFrame(raf); raf = 0; };

    const frame = (now) => {
      const dt = Math.min(now - last, 64);
      last = now;
      current += (target - current) * (1 - Math.exp(-dt / TAU));
      if (Math.abs(target - current) < 0.5) current = target;
      lastSet = current;
      window.scrollTo({ top: current, behavior: 'instant' });
      raf = current === target ? 0 : requestAnimationFrame(frame);
    };

    const scrollableInside = (start, dy) => {
      let el = start instanceof Element ? start : null;
      while (el && el !== document.body && el !== root) {
        const oy = getComputedStyle(el).overflowY;
        if ((oy === 'auto' || oy === 'scroll') && el.scrollHeight > el.clientHeight + 1) {
          if (dy < 0 && el.scrollTop > 0) return true;
          if (dy > 0 && el.scrollTop + el.clientHeight < el.scrollHeight - 1) return true;
        }
        el = el.parentElement;
      }
      return false;
    };

    const onWheel = (e) => {
      if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey || reduced()) return;
      if (Math.abs(e.deltaX) > Math.abs(e.deltaY) || document.querySelector('dialog[open]')) return;
      let dy = e.deltaY;
      if (e.deltaMode === 1) dy *= 40;
      else if (e.deltaMode === 2) dy *= window.innerHeight;
      const now = performance.now();
      if (e.deltaMode === 0 && Math.abs(dy) < NOTCH_MIN) { padUntil = now + 800; return; }
      if (now < padUntil || scrollableInside(e.target, dy)) return;
      e.preventDefault();
      if (!raf) sync();
      target = clamp(target + dy, 0, maxScroll());
      if (target === current) return;
      if (!raf) { last = now; raf = requestAnimationFrame(frame); }
    };

    const onScroll = () => {
      if (raf && Math.abs(window.scrollY - lastSet) < 2) return;
      stop();
      sync();
    };

    window.addEventListener('wheel', onWheel, { passive: false });
    window.addEventListener('scroll', onScroll, { passive: true });
    window.addEventListener('resize', () => { if (!raf) sync(); });
    motionQuery.addEventListener('change', () => { if (reduced()) { stop(); sync(); } });
    sync();
  })();

  /* ---------- Шапка и выпрямление hero при прокрутке ---------- */
  const header = $('.site-header');
  const heroVisual = $('.hero-visual');
  let scrollQueued = false;
  const paintScroll = () => {
    scrollQueued = false;
    header.classList.toggle('is-stuck', window.scrollY > 8);
    if (heroVisual && !reduced()) heroVisual.style.setProperty('--p', clamp(window.scrollY / 460, 0, 1).toFixed(3));
  };
  window.addEventListener('scroll', () => {
    if (!scrollQueued) { scrollQueued = true; requestAnimationFrame(paintScroll); }
  }, { passive: true });
  paintScroll();

  /* ---------- Появление блоков ---------- */
  if ('IntersectionObserver' in window && !reduced()) {
    root.classList.add('reveal-ready');
    const io = new IntersectionObserver((entries) => {
      entries.forEach((en) => {
        if (en.isIntersecting) { en.target.classList.add('is-in'); io.unobserve(en.target); }
      });
    }, { rootMargin: '0px 0px -6% 0px', threshold: 0.06 });
    $$('.reveal').forEach((el) => io.observe(el));
  }

  /* ---------- Демо: сцены на реальных скриншотах ---------- */
  const stage = $('#stage');
  const sceneList = $('#scenes');
  const sceneTabs = $$('.scene', sceneList);
  const scenePanels = sceneTabs.map((t) => document.getElementById(t.getAttribute('aria-controls')));
  scenePanels.forEach((p) => { p.tabIndex = 0; });

  const selectScene = (index, focus) => {
    sceneTabs.forEach((tab, i) => {
      const on = i === index;
      tab.setAttribute('aria-selected', String(on));
      tab.tabIndex = on ? 0 : -1;
      scenePanels[i].classList.toggle('is-active', on);
    });
    stage.dataset.scene = sceneTabs[index].dataset.scene;
    if (focus) sceneTabs[index].focus();
  };
  sceneTabs.forEach((tab, i) => tab.addEventListener('click', () => selectScene(i, false)));
  sceneList.addEventListener('keydown', (e) => {
    const i = sceneTabs.indexOf(document.activeElement);
    if (i < 0 || e.ctrlKey || e.metaKey || e.altKey) return;
    let n = -1;
    if (e.key === 'ArrowRight' || e.key === 'ArrowDown') n = (i + 1) % sceneTabs.length;
    else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') n = (i - 1 + sceneTabs.length) % sceneTabs.length;
    else if (e.key === 'Home') n = 0;
    else if (e.key === 'End') n = sceneTabs.length - 1;
    if (n >= 0) { e.preventDefault(); selectScene(n, true); }
  });

  /* ---------- Поддержка: модальное окно ---------- */
  const dlg = $('#support-dialog');
  let opener = null;
  let downOnBackdrop = false;

  const focusables = () => $$('button:not([disabled]), a[href], [tabindex]:not([tabindex="-1"])', dlg)
    .filter((el) => el.getClientRects().length > 0);

  $$('[data-support-open]').forEach((btn) => btn.addEventListener('click', () => {
    opener = btn;
    if (typeof dlg.showModal === 'function') dlg.showModal();
    else dlg.setAttribute('open', '');
  }));
  $$('[data-support-close]').forEach((btn) => btn.addEventListener('click', () => dlg.close()));
  dlg.addEventListener('pointerdown', (e) => { downOnBackdrop = e.target === dlg; });
  dlg.addEventListener('click', (e) => {
    if (e.target === dlg && downOnBackdrop) dlg.close();
    downOnBackdrop = false;
  });
  dlg.addEventListener('keydown', (e) => {
    if (e.key !== 'Tab') return;
    const items = focusables();
    if (!items.length) return;
    const first = items[0];
    const lastItem = items[items.length - 1];
    if (e.shiftKey && document.activeElement === first) { e.preventDefault(); lastItem.focus(); }
    else if (!e.shiftKey && document.activeElement === lastItem) { e.preventDefault(); first.focus(); }
  });
  dlg.addEventListener('close', () => {
    if (opener) opener.focus({ preventScroll: true });
    $$('.copy.is-done', dlg).forEach(resetCopy);
  });

  const copyStatus = $('#copy-status');
  const tr = (key, fallback) => (window.BunI18n ? window.BunI18n.t(key) : fallback);
  function copyLabel(btn) {
    const key = btn.dataset.copyLabelKey;
    if (key) return tr(key, btn.dataset.copyLabel || 'Скопировать адрес');
    return btn.dataset.copyLabel || 'Скопировать адрес';
  }
  function resetCopy(btn) {
    btn.classList.remove('is-done');
    $('.copy-text', btn).textContent = copyLabel(btn);
    copyStatus.textContent = '';
  }
  const selectNode = (node) => {
    const sel = window.getSelection();
    const range = document.createRange();
    range.selectNodeContents(node);
    sel.removeAllRanges();
    sel.addRange(range);
    return sel;
  };
  const copyText = async (node) => {
    const text = node.textContent.trim();
    if (navigator.clipboard && window.isSecureContext) {
      try { await navigator.clipboard.writeText(text); return true; } catch (_) { /* пробуем запасной путь */ }
    }
    const sel = selectNode(node);
    let ok = false;
    try { ok = document.execCommand('copy'); } catch (_) { ok = false; }
    if (ok) sel.removeAllRanges();
    return ok;
  };
  const copyTimers = new WeakMap();
  $$('[data-copy]').forEach((btn) => btn.addEventListener('click', async () => {
    const node = document.getElementById(btn.dataset.copy);
    const ok = await copyText(node);
    clearTimeout(copyTimers.get(btn));
    $('.copy-text', btn).textContent = ok ? tr('copy.copied', 'Скопировано') : tr('copy.selected', 'Выделено — Ctrl+C');
    btn.classList.toggle('is-done', ok);
    copyStatus.textContent = ok
      ? (btn.dataset.copyStatusKey
        ? tr(btn.dataset.copyStatusKey, 'Адрес скопирован в буфер обмена')
        : (btn.dataset.copyStatus || 'Адрес скопирован в буфер обмена'))
      : (btn.dataset.copyStatusFailKey
        ? tr(btn.dataset.copyStatusFailKey, 'Адрес выделен, нажмите Ctrl+C')
        : (btn.dataset.copyStatusFail || 'Адрес выделен, нажмите Ctrl+C'));
    if (!ok) selectNode(node);
    copyTimers.set(btn, setTimeout(() => resetCopy(btn), 2400));
  }));
})();
