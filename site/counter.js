(() => {
  'use strict';

  // Общий счётчик визитов: один POST на загрузку страницы, без cookie и идентификаторов.
  // Если API недоступен (например, локальный предпросмотр) — молча ничего не показываем.
  const countEls = document.querySelectorAll('[data-visits-count]');
  const wrapEls = document.querySelectorAll('[data-visits]');
  if (!countEls.length) return;
  // Локальный предпросмотр без Worker: не шумим запросом в консоли и не считаем.
  if (['127.0.0.1', 'localhost', '::1', '[::1]'].includes(location.hostname)) return;

  fetch('/api/hit', { method: 'POST', credentials: 'omit', cache: 'no-store', keepalive: true })
    .then((response) => (response.ok ? response.json() : null))
    .then((data) => {
      if (!data || typeof data.visits !== 'number') return;
      const text = data.visits.toLocaleString(document.documentElement.lang || 'ru');
      countEls.forEach((el) => { el.textContent = text; });
      wrapEls.forEach((el) => { el.hidden = false; });
    })
    .catch(() => {});
})();
