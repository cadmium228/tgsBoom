import assert from 'node:assert/strict';
import test from 'node:test';
import vm from 'node:vm';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
const dir = process.argv[2],
  page = readFileSync(join(dir, 'index.html'), 'utf8'),
  code = readFileSync(join(dir, 'app.js'), 'utf8');
const ids = [...page.matchAll(/\bid="([^"]+)"/g)].map((m) => m[1]);
const tick = () => new Promise((r) => setImmediate(r));
const wait = () => {
  let resolve, reject;
  const promise = new Promise((ok, no) => {
    resolve = ok;
    reject = no;
  });
  return { resolve, reject, promise };
};
function fresh(config = {}) {
  let document;
  class Node {
    constructor(id) {
      Object.assign(this, {
        id,
        hidden: false,
        disabled: false,
        value: '',
        checked: false,
        textContent: '',
        open: false,
        dataset: {},
        attrs: {},
        listeners: {},
        children: [],
        scrollTop: 0,
        scrollHeight: 20,
        clientHeight: 20,
      });
    }
    addEventListener(k, f) {
      this.listeners[k] = f;
    }
    async fire(k, props = {}) {
      const e = {
        type: k,
        target: this,
        preventDefault() {
          this.defaultPrevented = true;
        },
        ...props,
      };
      await this.listeners[k]?.(e);
      await tick();
      return e;
    }
    setAttribute(k, v) {
      this.attrs[k] = v;
    }
    toggleAttribute(k, b) {
      if (b) this.attrs[k] = '';
      else delete this.attrs[k];
    }
    removeAttribute(k) {
      delete this.attrs[k];
    }
    focus() {
      document.activeElement = this;
    }
    append(...x) {
      for (const n of x) {
        this.children.push(n);
        n.parent = this;
      }
    }
    replaceChildren() {
      this.children = [];
    }
    get childElementCount() {
      return this.children.length;
    }
    get firstElementChild() {
      return this.children[0];
    }
    remove() {
      this.parent.children.splice(this.parent.children.indexOf(this), 1);
    }
    showModal() {
      this.open = true;
    }
    close() {
      this.open = false;
    }
  }
  const e = Object.fromEntries(ids.map((id) => [id, new Node(id)]));
  document = new Node('document');
  document.body = new Node('body');
  document.activeElement = document.body;
  document.documentElement = new Node('html');
  document.getElementById = (id) => {
    assert(id in e);
    return e[id];
  };
  document.createElement = (tag) => new Node(tag);
  const state = {
    settings: {
      output_dir: 'D:\\root',
      last_format: 'auto',
      overwrite: false,
      save_token: false,
      ffmpeg_path: '',
      resolution: 1,
      fps: 0,
      ...config.settings,
    },
    has_token: !!config.source,
    token_source: config.source || null,
    version: '3.1.0',
  };
  const calls = [],
    listeners = new Map(),
    timers = new Map();
  let serial = 0;
  const handlers = { bootstrap: () => structuredClone(state), ...config.handlers };
  const window = {};
  if (!config.offline)
    window.__TAURI__ = {
      core: {
        async invoke(name, args) {
          calls.push({ name, args });
          return handlers[name]?.(args);
        },
      },
      event: {
        async listen(name, fn) {
          assert(!listeners.has(name));
          listeners.set(name, fn);
          return () => listeners.delete(name);
        },
      },
    };
  vm.runInNewContext(
    code,
    {
      window,
      document,
      matchMedia: () => ({ matches: false }),
      setTimeout: (f) => {
        const i = ++serial;
        timers.set(i, f);
        return i;
      },
      clearTimeout: (i) => timers.delete(i),
    },
    { filename: 'ui/app.js' },
  );
  return {
    e,
    state,
    calls,
    listeners,
    timers,
    handlers,
    document,
    async key(key, extra = {}) {
      return document.fire('keydown', { key, code: key, ...extra });
    },
    emit(name, payload) {
      listeners.get(name)?.({ payload });
    },
    async edit(id, value) {
      e[id].value = value;
      await e['job-form'].fire('input', { target: e[id] });
    },
    async submit() {
      await e['job-form'].fire('submit');
    },
    log() {
      return e['log-entries'].children
        .map((x) => x.children.map((k) => k.textContent).join('  '))
        .join('\n');
    },
    count(n) {
      return calls.filter((x) => x.name === n).length;
    },
    last(n) {
      return calls.filter((x) => x.name === n).at(-1)?.args;
    },
  };
}
const report = (over = {}) => ({
  report: {
    converted: 1,
    skipped: 1,
    failed: 0,
    cancelled: false,
    output_dir: 'D:\\root\\Pack',
    ...over,
  },
  error: null,
});
async function ready(c = {}) {
  const h = fresh(c);
  await tick();
  return h;
}
async function working(h) {
  await h.edit('sticker-set', 'Pack');
  await h.submit();
}
test('WebView2 accelerators share validation and do not start duplicate jobs', async () => {
  const h = await ready({ source: 'vault' });
  h.emit('main-shortcut', 'start');
  await tick();
  assert.equal(h.count('start_job'), 0);
  assert.equal(h.document.activeElement, h.e['sticker-set']);
  await h.edit('sticker-set', 'Pack');
  h.emit('main-shortcut', 'start');
  h.emit('main-shortcut', 'start');
  await tick();
  assert.equal(h.count('start_job'), 1);
  h.emit('job-finished', report());
  h.emit('main-shortcut', 'open');
  await tick();
  assert.equal(h.last('open_output').path, h.state.settings.output_dir + '\\Pack');
});
test('startup config, no secret returned to input, all listeners registered once', async () => {
  let h = await ready({
    source: 'vault',
    settings: { save_token: true, last_format: 'png', overwrite: true, resolution: 2, fps: 60 },
  });
  assert.equal(h.e.token.value, '');
  assert.equal(h.e.token.placeholder, '••••••••');
  assert.equal(h.e['save-token'].checked, true);
  assert.equal(h.e.format.value, 'png');
  assert.equal(h.e.overwrite.checked, true);
  assert.equal(h.e.resolution.value, '2');
  assert.equal(h.e.fps.value, '60');
  assert.equal(h.e.fields.disabled, false);
  assert.equal(h.e.start.disabled, false);
  assert.equal(h.e.cancel.disabled, true);
  assert.deepEqual([...h.listeners.keys()].sort(), [
    'close-confirm',
    'job-finished',
    'job-progress',
    'main-shortcut',
  ]);
});
test('missing bridge reports startup failure and retry, not fake operation', async () => {
  let h = await ready({ offline: true });
  assert.match(h.e['boot-error'].textContent, /браузере/);
  assert.equal(h.e.fields.disabled, true);
  assert.match(h.e['start-label'].textContent, /Повторить/);
  assert.equal(h.count('start_job'), 0);
});
test('bootstrap error removes listeners, retry attaches once', async () => {
  let n = 0,
    h = await ready({
      handlers: {
        bootstrap: () => {
          ++n;
          throw new Error('Ошибка локальных настроек');
        },
      },
    });
  assert.match(h.e['boot-error'].textContent, /локальных настроек/);
  assert.equal(h.listeners.size, 0);
  h.handlers.bootstrap = () => h.state;
  await h.key('F5');
  assert.equal(h.listeners.size, 4);
  assert.equal(h.e.fields.disabled, false);
});
test('bootstrap deadline ignores late responses and allows restart', async () => {
  const delayed = wait(),
    h = fresh({ handlers: { bootstrap: () => delayed.promise } });
  await tick();
  for (const fn of [...h.timers.values()]) fn();
  await tick();
  assert.match(h.e['boot-error'].textContent, /15 секунд/);
  h.handlers.bootstrap = () => h.state;
  await h.submit();
  delayed.resolve({ ...h.state, version: 'stale' });
  await tick();
  assert.equal(h.e.version.textContent, 'v3.1.0');
  assert.equal(h.listeners.size, 4);
});
test('validation focuses first invalid field, preserves typed data, no IPC start', async () => {
  let h = await ready();
  await h.submit();
  assert.equal(h.document.activeElement, h.e.token);
  assert.equal(h.e.token.attrs['aria-invalid'], 'true');
  await h.edit('token', 'local fixture');
  await h.submit();
  assert.equal(h.document.activeElement, h.e['sticker-set']);
  assert.equal(h.e.token.value, 'local fixture');
  assert.equal(h.count('start_job'), 0);
});
test('exact start args allow vault replacement, folder/format/quality; no implicit forget', async () => {
  let h = await ready({ source: 'vault', settings: { save_token: true } });
  await h.edit('token', '  replacement fixture  ');
  await h.edit('format', 'prores-mov');
  h.e.resolution.value = '4';
  h.e.fps.value = '120';
  h.e.overwrite.checked = true;
  h.e['save-token'].checked = false;
  await h.edit('sticker-set', '  Pack  ');
  await h.submit();
  const req = JSON.parse(JSON.stringify(h.last('start_job')));
  assert.deepEqual(req, {
    request: {
      token: 'replacement fixture',
      sticker_set: 'Pack',
      output_root: 'D:\\root',
      format_id: 'prores-mov',
      overwrite: true,
      save_token: false,
      resolution: 4,
      fps: 120,
    },
  });
  assert.equal(h.e.fields.disabled, true);
  assert.equal(h.e.start.disabled, true);
  await h.key('F5');
  assert.equal(h.count('start_job'), 1);
  h.emit('job-finished', report());
  assert.equal(h.count('forget_token'), 0);
});
for (const saved of [false, true])
  test(`environment wins; stored preference ${saved} retained, env-only has no forget`, async () => {
    let h = await ready({ source: 'environment', settings: { save_token: saved } });
    assert.equal(h.e.token.disabled, true);
    assert.equal(h.e['save-token'].disabled, true);
    assert.equal(h.e.forget.hidden, !saved);
    assert.match(h.e['token-source'].textContent, /TELEGRAM_BOT_TOKEN/);
    await working(h);
    assert.equal(h.last('start_job').request.token, '');
    assert.equal(h.last('start_job').request.save_token, saved);
    assert.equal(h.count('forget_token'), 0);
  });
test('frame numerator and item counts are separate; no fabricated final 100% on cancellation', async () => {
  let h = await ready({ source: 'vault' });
  await working(h);
  h.emit('job-progress', { stage: 'download', message: 'Загрузка', current: 4, total: 4, sticker: 'd' });
  assert.equal(h.e.progress.value, 0);
  h.emit('job-progress', { stage: 'item', message: 'Пропущен', current: 4, total: 4, sticker: 'd' });
  h.emit('job-progress', { stage: 'frames', message: 'Кадр 9/45', current: 9, total: 45, sticker: 'b' });
  assert.match(h.e['measure-label'].textContent, /Кадры: 9 из 45/);
  assert.equal(h.e['measure-value'].textContent, '20 %');
  assert.doesNotMatch(h.log(), /Кадр 9/);
  h.emit('job-progress', { stage: 'encode', message: 'Кодирование', current: 4, total: 4, sticker: 'b' });
  assert.equal(h.e['measure-value'].textContent, '25 %');
  h.emit('job-finished', report({ converted: 0, cancelled: true }));
  assert.equal(h.e['measure-value'].textContent, '25 %');
  assert.match(h.e['operation-state'].textContent, /отменена/);
  assert.equal(h.e.fields.disabled, false);
  assert.match(h.log(), /\d\d:\d\d:\d\d/);
});
test('queued Escape during pending start, repeated cancel and F5 are idempotent', async () => {
  const l = wait(),
    h = await ready({ source: 'vault', handlers: { start_job: () => l.promise } });
  await working(h);
  await h.key('Escape');
  await h.key('Escape');
  await h.key('F5');
  assert.equal(h.count('cancel_job'), 0);
  l.resolve();
  await tick();
  assert.equal(h.count('cancel_job'), 1);
  await h.key('Escape');
  assert.equal(h.count('cancel_job'), 1);
  assert.equal(h.count('start_job'), 1);
  h.emit('job-finished', report({ cancelled: true }));
  assert.equal(h.e.start.disabled, false);
});
test('cancel rejection allows retry and does not unlock form early', async () => {
  const h = await ready({
    source: 'vault',
    handlers: {
      cancel_job: () => {
        throw 'Отказ';
      },
    },
  });
  await working(h);
  await h.key('Escape');
  assert.equal(h.e.cancel.disabled, false);
  assert.equal(h.e.fields.disabled, true);
  h.handlers.cancel_job = () => {};
  await h.key('Escape');
  assert.equal(h.count('cancel_job'), 2);
  assert.equal(h.e.cancel.disabled, true);
});
test('finish before ACK or late rejection cannot clobber a later job', async () => {
  const l = wait(),
    h = await ready({ source: 'vault', handlers: { start_job: () => l.promise } });
  await working(h);
  h.emit('job-finished', report());
  h.handlers.start_job = () => {};
  await working(h);
  l.reject(new Error('старый ответ'));
  await tick();
  assert.equal(h.e.fields.disabled, true);
  assert.doesNotMatch(h.log(), /старый ответ/);
  assert.equal(h.count('start_job'), 2);
});
test('typed and URL encoded credentials redacted, untrusted markup stays a text node; retry keeps inputs', async () => {
  let h = await ready({ source: 'vault' });
  const value = 'Private:FixtureOnly';
  await h.edit('token', value);
  h.handlers.start_job = () => {
    throw `${value} ${encodeURIComponent(value)} ${encodeURIComponent(value).replace('%3A', '%3a')} <i>ошибка</i>`;
  };
  await working(h);
  assert.equal(h.e.token.value, value);
  assert.match(h.e['operation-detail'].textContent, /<i>ошибка<\/i>/);
  assert.doesNotMatch(h.log(), /Private|FixtureOnly/);
  assert.match(h.e['start-label'].textContent, /Повторить/);
  h.handlers.start_job = () => {};
  await h.submit();
  assert.equal(h.count('start_job'), 2);
  h.emit('job-finished', { report: null, error: 'Ошибка 999999:abcdefghijklmnopqrstuvwxyz' });
  assert.doesNotMatch(h.log(), /999999|abcdefgh/);
});
test('partial, empty and malformed results never claim clean completion', async () => {
  let h = await ready({ source: 'vault' });
  await working(h);
  h.emit('job-finished', report({ failed: 1 }));
  assert.match(h.e['operation-state'].textContent, /ошибками/);
  await h.submit();
  h.emit('job-finished', report({ converted: 0, skipped: 0 }));
  assert.match(h.e['operation-state'].textContent, /нет анимированных/);
  assert.equal(h.e.progress.hidden, true);
  await h.submit();
  h.emit('job-finished', { report: null, error: null });
  assert.match(h.e['operation-state'].textContent, /не выполнена/);
  assert.equal(h.e.start.disabled, false);
});
test('picker cancel preserves path, report path is used by Ctrl+O until root is edited', async () => {
  let h = await ready({ source: 'vault' });
  h.handlers.pick_folder = () => null;
  await h.e.browse.fire('click');
  assert.equal(h.last('pick_folder').current, 'D:\\root');
  assert.equal(h.e['output-root'].value, 'D:\\root');
  h.handlers.pick_folder = () => 'E:\\picked';
  await h.e.browse.fire('click');
  assert.equal(h.e['output-root'].value, 'E:\\picked');
  await working(h);
  h.emit('job-finished', report());
  await h.key('щ', { ctrlKey: true, code: 'KeyO' });
  assert.equal(h.last('open_output').path, 'D:\\root\\Pack');
  await h.edit('output-root', 'D:\\edited');
  await h.key('o', { ctrlKey: true });
  assert.equal(h.last('open_output').path, 'D:\\edited');
  h.handlers.open_output = () => {
    throw 'Нет папки';
  };
  await h.e['open-output'].fire('click');
  assert.match(h.e['utility-note'].textContent, /Нет папки/);
  await h.edit('output-root', ' ');
  assert.equal(h.e['open-output'].disabled, true);
});
test('forget requires an explicit confirmation; failure is recoverable', async () => {
  let h = await ready({ source: 'vault', settings: { save_token: true } });
  await h.e.forget.fire('click');
  assert.equal(h.document.activeElement, h.e.dismiss);
  await h.e.dismiss.fire('click');
  assert.equal(h.count('forget_token'), 0);
  h.handlers.forget_token = () => {
    throw 'Хранилище занято';
  };
  await h.e.forget.fire('click');
  await h.e.confirm.fire('click');
  assert.equal(h.e.forget.hidden, false);
  assert.equal(h.e['save-token'].checked, true);
  h.handlers.forget_token = () => {};
  await h.e.forget.fire('click');
  await h.e.confirm.fire('click');
  assert.equal(h.e['save-token'].checked, false);
  assert.equal(h.e.forget.hidden, true);
  assert.equal(h.e.token.required, true);
  assert.equal(h.e.token.value, '');
});
test('close event requires confirmation, dialog Escape does not cancel the job', async () => {
  let h = await ready({ source: 'vault' });
  await working(h);
  h.emit('close-confirm', null);
  assert.equal(h.e.confirmation.open, true);
  await h.key('Escape');
  assert.equal(h.count('cancel_job'), 0);
  await h.e.dismiss.fire('click');
  assert.equal(h.count('confirm_close'), 0);
  h.emit('close-confirm', null);
  await h.e.confirm.fire('click');
  assert.equal(h.count('confirm_close'), 1);
  assert.equal(h.e.cancel.disabled, true);
  assert.equal(h.count('cancel_job'), 0);
});
test('bounded journal accepts literal strings, late events after finish are ignored', async () => {
  let h = await ready({ source: 'vault' });
  await working(h);
  for (let i = 0; i < 1004; i++)
    h.emit('job-progress', { stage: 'metadata', message: `шаг ${i}`, current: 0, total: 0, sticker: '' });
  assert.equal(h.e['log-entries'].childElementCount, 1000);
  h.emit('job-finished', report());
  const n = h.log();
  h.emit('job-progress', { stage: 'download', message: 'late' });
  assert.equal(h.log(), n);
});
