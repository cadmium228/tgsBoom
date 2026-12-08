(() => {
  'use strict';

  const el = id => document.getElementById(id);
  const form = el('job-form'), token = el('token'), pack = el('sticker-set'), output = el('output-root');
  const format = el('format'), save = el('save-token'), forget = el('forget');
  const resolution = el('resolution'), fps = el('fps');
  const start = el('start'), cancel = el('cancel'), open = el('open-output');
  const log = el('log'), entries = el('log-entries'), dialog = el('confirmation');
  const clock = new Intl.DateTimeFormat('ru-RU', {hour: '2-digit', minute: '2-digit', second: '2-digit', hourCycle: 'h23'});
  const numbers = new Intl.NumberFormat('ru-RU');
  const hints = {
    auto: 'По доступным кодекам FFmpeg.',
    'webm-vp9': 'Компактное видео с альфа-каналом.',
    'prores-mov': 'Видео с альфа-каналом для монтажа.',
    'qtrle-mov': 'Сжатие без потерь, с альфа-каналом.',
    'prores-mxf': 'ProRes 4444 в контейнере MXF.',
    'webm-vp8': 'Видео с прозрачностью для программ с поддержкой VP8.',
    png: 'Отдельный PNG-файл для каждого кадра.'
  };
  const stages = {metadata: 'Получение стикерпака', download: 'Скачивание', render: 'Подготовка рендера',
    convert: 'Конвертация стикера', frames: 'Рендеринг кадров', encode: 'Кодирование видео', item: 'Обработка стикеров', done: 'Завершение конвертации'};
  let connection = 'initial', attempt = 0, job = null, bridge, credentialsRevision = 0;
  let hasToken = false, fromEnvironment = false, canForget = false, retry = false;
  let changing = false, opening = false, closing = false, outputDir = '', dialogAction = '';

  function safe(value, extra = '') {
    let text = typeof value === 'string' ? value : typeof value?.message === 'string' ? value.message : '';
    for (const secret of new Set([token.value.trim(), job?.secret, extra])) {
      if (!secret) continue;
      text = text.replaceAll(secret, '‹скрыто›');
      try {
        const encoded = encodeURIComponent(secret);
        text = text.replaceAll(encoded, '‹скрыто›').replaceAll(encoded.replace(/%[0-9A-F]{2}/g, part => part.toLowerCase()), '‹скрыто›');
      } catch { /* Unpaired UTF-16 has no URL encoding. */ }
    }
    return text.replace(/\d{4,16}(?::|%(?:25)*3a)[a-z0-9_-]{8,}/gi, '‹скрыто›')
      .replace(/(api\.telegram\.org\/(?:file\/)?bot)[^\s/?#]+/gi, '$1‹скрыто›')
      .replace(/[\u0000-\u0008\u000b-\u001f\u007f\u202a-\u202e\u2066-\u2069]/g, '').trim();
  }
  function text(id, value) {
    const node = el(id);
    if (node.textContent !== value) node.textContent = value;
  }
  function optional(id, value) {
    text(id, value);
    el(id).hidden = !value;
  }
  function status(title, detail = '') {
    text('operation-state', title);
    optional('operation-detail', detail);
  }
  function append(message) {
    if (!message) return;
    const atEnd = log.scrollHeight - log.scrollTop - log.clientHeight < 3;
    const row = document.createElement('li'), time = document.createElement('time'), content = document.createElement('span');
    const now = new Date();
    time.dateTime = now.toISOString(); time.textContent = clock.format(now);
    content.textContent = message;
    row.append(time, content);
    el('empty-log').hidden = true;
    entries.append(row);
    if (entries.childElementCount > 1000) entries.firstElementChild.remove();
    if (atEnd) log.scrollTop = log.scrollHeight;
  }
  function utility(message) {
    text('utility-note', message);
    append(message);
  }
  function failure(prefix, error) {
    const detail = safe(error);
    return detail ? `${prefix} ${detail}` : prefix;
  }
  function meter(unit = 'Прогресс', current = 0, total = 0) {
    const bar = el('progress');
    const known = Number.isSafeInteger(current) && current >= 0 && Number.isSafeInteger(total) && total > 0;
    bar.hidden = !known;
    if (known) {
      const n = Math.min(current, total);
      const label = `${unit}: ${numbers.format(n)} из ${numbers.format(total)}`;
      text('measure-label', label);
      text('measure-value', `${Math.floor(n * 100 / total)} %`);
      bar.max = total; bar.value = n;
      bar.setAttribute('aria-valuetext', label);
    } else {
      text('measure-label', unit); text('measure-value', '—');
    }
  }
  function updateControls() {
    const ready = connection === 'ready';
    el('fields').disabled = !ready || !!job || changing || closing;
    token.disabled = fromEnvironment;
    save.disabled = fromEnvironment;
    forget.hidden = !canForget;
    start.disabled = (!ready && connection !== 'error') || !!job || changing || closing;
    cancel.disabled = !job || job.cancelRequested || closing;
    open.disabled = !ready || opening || changing || closing || !(outputDir || output.value.trim());
    text('start-label', connection === 'error' ? 'Повторить подключение' : job ? (job.accepted ? 'Конвертация идёт' : 'Запуск…') : retry ? 'Повторить конвертацию' : 'Начать конвертацию');
    text('cancel-label', job?.cancelRequested ? 'Отмена запрошена' : 'Отменить');
    el('play-icon').toggleAttribute('hidden', connection === 'error');
    start.setAttribute('aria-busy', String(!!job));
  }
  function applySource(data) {
    hasToken = data.has_token;
    fromEnvironment = hasToken && data.token_source === 'environment';
    canForget = data.token_source === 'vault' || data.settings.save_token;
    token.required = !hasToken;
    token.placeholder = hasToken ? '••••••••' : 'Токен от BotFather';
    optional('token-source', fromEnvironment ? 'Действует TELEGRAM_BOT_TOKEN. Чтобы сменить бота, измените переменную среды и перезапустите tgsBoom.' : hasToken ? 'Сохранён в Windows. Можно ввести другой.' : '');
  }
  function checkBootstrap(data) {
    const s = data?.settings;
    if (!s || typeof s.output_dir !== 'string' || typeof s.last_format !== 'string' || typeof s.overwrite !== 'boolean' ||
        typeof s.save_token !== 'boolean' || !Number.isInteger(s.resolution) || ![0, 1, 2, 4].includes(s.resolution) ||
        !Number.isInteger(s.fps) || ![0, 60, 120].includes(s.fps) ||
        typeof data.has_token !== 'boolean' || typeof data.version !== 'string' ||
        ![null, 'environment', 'vault'].includes(data.token_source)) throw new Error('Получены неполные настройки.');
    return data;
  }
  function bootFailure(error, missing) {
    connection = 'error';
    const detail = missing ? 'Откройте настольное приложение tgsBoom. В обычном браузере конвертация недоступна.' :
      failure('Не удалось загрузить настройки или подключить события. Повторите подключение.', error);
    optional('boot-error', detail); status('Приложение не подключено'); append(detail); updateControls();
  }
  async function bootstrap() {
    if (connection === 'loading' || connection === 'ready') return;
    const id = ++attempt, subscribed = [];
    function detach() { for (const off of subscribed.splice(0)) Promise.resolve().then(off).catch(() => {}); }
    connection = 'loading'; optional('boot-error', ''); status('Загрузка настроек…'); meter(); updateControls();
    const api = window.__TAURI__;
    if (typeof api?.core?.invoke !== 'function' || typeof api?.event?.listen !== 'function') { bootFailure('', true); return; }
    bridge = api.core;
    const timer = setTimeout(() => {
      if (attempt !== id) return;
      ++attempt; detach(); bootFailure('Приложение не ответило за 15 секунд.', false);
    }, 15000);
    try {
      for (const [name, callback] of [['job-progress', e => onProgress(e.payload)], ['job-finished', e => onFinished(e.payload)], ['close-confirm', () => ask('close')], ['main-shortcut', e => { if (e.payload === 'start') void begin(); else if (e.payload === 'open') void openOutput(); }]]) {
        const off = await api.event.listen(name, callback);
        if (id !== attempt) { await off(); return; }
        subscribed.push(off);
      }
      const data = checkBootstrap(await bridge.invoke('bootstrap'));
      if (id !== attempt) return;
      output.value = data.settings.output_dir;
      format.value = Object.hasOwn(hints, data.settings.last_format) ? data.settings.last_format : 'auto';
      text('format-hint', hints[format.value]);
      resolution.value = String(data.settings.resolution);
      fps.value = String(data.settings.fps);
      el('overwrite').checked = data.settings.overwrite;
      applySource(data); save.checked = data.settings.save_token;
      optional('version', data.version ? `v${safe(data.version)}` : '');
      connection = 'ready'; status('Готов к работе'); updateControls();
      if (document.activeElement === document.body && matchMedia('(pointer: fine)').matches) (hasToken ? pack : token).focus({preventScroll: true});
    } catch (error) {
      if (id === attempt) { detach(); bootFailure(error, false); }
    } finally { clearTimeout(timer); }
  }
  async function refreshSource() {
    const rev = ++credentialsRevision;
    try {
      const data = checkBootstrap(await bridge.invoke('bootstrap'));
      if (rev !== credentialsRevision) return;
      applySource(data); updateControls();
    } catch (error) {
      if (rev === credentialsRevision) utility(failure('Не удалось проверить состояние хранилища Windows.', error));
    }
  }

  const validations = [
    [token, 'token-error', 'Укажите токен бота из BotFather.'],
    [pack, 'pack-error', 'Укажите ссылку или короткое имя стикерпака.'],
    [output, 'output-error', 'Укажите папку для результата.']
  ];
  function clearError(input, id) {
    input.removeAttribute('aria-invalid'); optional(id, '');
    if (el('operation-state').textContent === 'Проверьте поля формы' && validations.every(([, errorId]) => el(errorId).hidden)) status('Готов к работе');
  }
  function valid() {
    let first;
    for (const [input, id, message] of validations) {
      if (input.value.trim() || (input === token && hasToken)) { clearError(input, id); continue; }
      input.setAttribute('aria-invalid', 'true'); optional(id, message); first ??= input;
    }
    if (first) { status('Проверьте поля формы'); first.focus(); }
    return !first;
  }
  form.addEventListener('input', event => {
    for (const [input, id] of validations) if (event.target === input && (input.value.trim() || (input === token && hasToken))) clearError(input, id);
    if (event.target === output) outputDir = '';
    if (event.target === format) text('format-hint', hints[format.value]);
    retry = false; text('utility-note', ''); updateControls();
  });
  async function begin() {
    if (start.disabled || dialog.open) return;
    if (connection === 'error') { await bootstrap(); return; }
    if (!valid()) return;
    ++credentialsRevision;
    const request = {token: fromEnvironment ? '' : token.value.trim(), sticker_set: pack.value.trim(), output_root: output.value.trim(),
      format_id: format.value, overwrite: el('overwrite').checked, save_token: save.checked,
      resolution: Number(resolution.value), fps: Number(fps.value)};
    const run = {secret: request.token, checkVault: !fromEnvironment && request.save_token, accepted: false, cancelRequested: false, cancelSent: false,
      total: 0, items: new Set(), sticker: '', stage: ''};
    job = run; retry = false; outputDir = ''; entries.replaceChildren(); text('utility-note', '');
    status('Запуск конвертации…'); meter(); append('Запрошен запуск конвертации.'); updateControls();
    cancel.focus({preventScroll: true});
    try {
      await bridge.invoke('start_job', {request});
      // A short job can finish before start_job acknowledges the launch.
      if (job !== run) return;
      run.accepted = true;
      if (run.cancelRequested) void sendCancel(run);
      else if (!run.stage && !closing) status('Ожидание данных стикерпака…');
      updateControls();
    } catch (error) {
      if (job === run) finishFailure('Не удалось начать конвертацию', error);
    }
  }
  form.addEventListener('submit', event => { event.preventDefault(); void begin(); });
  function onProgress(p) {
    const run = job;
    if (!run || !p || typeof p.stage !== 'string') return;
    const stage = p.stage, message = safe(p.message), firstEvent = !run.accepted;
    run.accepted = true; run.stage = stage;
    if (p.sticker) run.sticker = safe(p.sticker);
    if (run.cancelRequested) void sendCancel(run);
    if (!run.cancelRequested && !closing) {
      const title = Object.hasOwn(stages, stage) ? stages[stage] : 'Конвертация';
      if (stage === 'metadata') status(message || title);
      else status(title, ['frames', 'download', 'convert', 'encode'].includes(stage) ? run.sticker || message : message);
    }
    if (Number.isSafeInteger(p.total) && p.total > 0) {
      if (stage === 'frames') meter('Кадры', p.current, p.total);
      else if (['render', 'download', 'convert', 'encode', 'item', 'done'].includes(stage)) {
        run.total = p.total;
        // Item indices identify stickers, not completion order (skips may arrive first).
        if (stage === 'item') run.items.add(p.sticker || p.current);
        meter('Обработано стикеров', stage === 'done' ? p.current : run.items.size, run.total);
      } else meter('Прогресс этапа', p.current, p.total);
    }
    if (stage !== 'frames' && stage !== 'done' && message) append(message);
    if (firstEvent) updateControls();
  }
  function release(repeat) {
    const returnFocus = document.activeElement === cancel || document.activeElement === document.body;
    job = null; retry = repeat; updateControls();
    if (dialog.open && dialogAction === 'close') describeClose();
    if (returnFocus && !dialog.open && !start.disabled) start.focus({preventScroll: true});
  }
  function finishFailure(title, error) {
    const detail = safe(error) || 'Проверьте параметры и повторите конвертацию.';
    status(title, detail); append(`${title}. ${detail}`); release(true);
  }
  function onFinished(payload) {
    if (!job) return;
    const run = job, r = payload?.report, err = safe(payload?.error);
    if (!r || ![r.converted, r.skipped, r.failed].every(n => Number.isSafeInteger(n) && n >= 0) || typeof r.cancelled !== 'boolean') {
      finishFailure('Конвертация не выполнена', err || 'Не получен отчёт о конвертации.');
    } else {
      const handled = r.converted + r.skipped + r.failed;
      outputDir = typeof r.output_dir === 'string' ? r.output_dir : '';
      const title = err ? 'Ошибка конвертации' : r.cancelled ? 'Конвертация отменена' : r.failed ? 'Завершено с ошибками' : handled ? 'Конвертация завершена' : 'В наборе нет анимированных TGS-стикеров';
      const summary = `Готово: ${numbers.format(r.converted)}; пропущено: ${numbers.format(r.skipped)}; ошибок: ${numbers.format(r.failed)}.`;
      const detail = err ? `${summary}\n${err}` : !handled && !r.cancelled ? 'Выберите другой стикерпак.' : summary;
      status(title, detail); append(`${title}. ${detail}`);
      meter('Обработано стикеров', handled, run.total || (!r.cancelled && !err ? handled : 0));
      release(!!err || r.cancelled || r.failed > 0);
    }
    if (run.checkVault && !closing) void refreshSource();
  }
  function requestCancel() {
    if (!job || cancel.disabled || dialog.open) return;
    job.cancelRequested = true; status('Отмена запрошена', 'Ожидание остановки текущей операции.');
    append('Запрошена отмена.'); updateControls();
    if (job.accepted) void sendCancel(job);
  }
  async function sendCancel(run) {
    if (run.cancelSent || closing) return;
    run.cancelSent = true;
    try { await bridge.invoke('cancel_job'); }
    catch (error) {
      if (job !== run) return;
      run.cancelSent = false; run.cancelRequested = false;
      const detail = failure('Попробуйте отменить ещё раз.', error);
      status('Не удалось запросить отмену', detail); utility(detail); updateControls();
    }
  }
  cancel.addEventListener('click', requestCancel);

  el('browse').addEventListener('click', async () => {
    if (el('fields').disabled) return;
    changing = true; text('utility-note', ''); updateControls();
    try {
      const selected = await bridge.invoke('pick_folder', {current: output.value.trim()});
      if (typeof selected === 'string' && selected) { output.value = selected; outputDir = ''; retry = false; clearError(output, 'output-error'); }
    } catch (error) { utility(failure('Не удалось выбрать папку. Введите путь вручную.', error)); }
    finally { changing = false; updateControls(); if (!dialog.open) output.focus({preventScroll: true}); }
  });
  async function openOutput() {
    if (open.disabled || dialog.open) return;
    opening = true; text('utility-note', ''); updateControls();
    try { await bridge.invoke('open_output', {path: outputDir || output.value.trim()}); utility('Папка вывода открыта.'); }
    catch (error) { utility(failure('Не удалось открыть папку. Проверьте, что она существует.', error)); }
    finally { opening = false; updateControls(); }
  }
  open.addEventListener('click', openOutput);
  function describeClose() {
    text('dialog-title', job ? 'Остановить конвертацию и выйти?' : 'Закрыть tgsBoom?');
    text('dialog-detail', job ? 'Программа запросит отмену и закроется после остановки.' : 'Текущая операция завершена.');
    text('dismiss', 'Остаться'); text('confirm', job ? 'Остановить и выйти' : 'Закрыть');
  }
  function ask(action) {
    if (closing || (dialog.open && dialogAction === 'close')) return;
    dialogAction = action;
    if (action === 'close') describeClose();
    else {
      text('dialog-title', 'Забыть сохранённый токен?');
      text('dialog-detail', fromEnvironment ? 'Токен будет удалён из хранилища Windows. Переменная среды не изменится.' : 'Токен будет удалён из хранилища Windows, поле ввода будет очищено.');
      text('dismiss', 'Оставить'); text('confirm', 'Забыть токен');
    }
    if (!dialog.open) dialog.showModal();
    el('dismiss').focus();
  }
  forget.addEventListener('click', () => ask('forget'));
  el('dismiss').addEventListener('click', () => dialog.close());
  el('confirm').addEventListener('click', async () => {
    const action = dialogAction;
    dialog.close();
    if (action === 'close') {
      closing = true; updateControls(); status('Ожидание закрытия…');
      try { await bridge.invoke('confirm_close'); }
      catch (error) { closing = false; const msg = failure('Не удалось закрыть программу.', error); status('Закрытие не выполнено', msg); utility(msg); updateControls(); }
    } else {
      changing = true; ++credentialsRevision; updateControls();
      try {
        await bridge.invoke('forget_token');
        token.value = ''; save.checked = false; applySource({has_token: fromEnvironment, token_source: fromEnvironment ? 'environment' : null, settings: {save_token: false}});
        canForget = false; utility('Сохранённый токен удалён.');
      } catch (error) { utility(failure('Не удалось удалить сохранённый токен. Повторите попытку.', error)); }
      finally { changing = false; updateControls(); if (!dialog.open) (fromEnvironment ? pack : token).focus({preventScroll: true}); }
    }
  });
  document.addEventListener('pointerdown', () => { document.documentElement.dataset.input = 'pointer'; }, true);
  document.addEventListener('keydown', event => {
    if (event.key === 'Tab') document.documentElement.dataset.input = 'keyboard';
    if (event.isComposing || event.defaultPrevented || event.altKey || event.metaKey || event.shiftKey) return;
    const openKey = event.ctrlKey && (event.code === 'KeyO' || event.key.toLowerCase() === 'o');
    const startKey = !event.ctrlKey && event.key === 'F5';
    if (startKey || openKey) {
      event.preventDefault();
      if (!event.repeat && !dialog.open) { if (openKey) void openOutput(); else void begin(); }
    } else if (!dialog.open && !event.ctrlKey && event.key === 'Escape' && job) {
      event.preventDefault(); if (!event.repeat) requestCancel();
    } else if (event.ctrlKey && event.code === 'KeyA' && document.activeElement === log) {
      event.preventDefault(); const range = document.createRange(); range.selectNodeContents(entries);
      const selection = window.getSelection(); selection.removeAllRanges(); selection.addRange(range);
    }
  });
  void bootstrap();
})();
