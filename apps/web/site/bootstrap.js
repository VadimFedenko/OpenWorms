// SPDX-License-Identifier: 0BSD
(() => {
  const maxLanguageBytes = 256 * 1024;
  const preference = 'openworms.language';
  const byId = id => document.getElementById(id);
  const detail = error => String(error?.message ?? error ?? '');
  const fallback = new Map([
    ['web.bootstrap_failed', 'The replay viewer could not start. {error}'],
    ['web.invalid_language', 'Invalid language catalog at line {line}.'],
  ]);
  let overrides = new Map();
  let selectLanguage;
  const languageChanged = new Set();

  function text(key, fields = {}) {
    return (overrides.get(key) ?? fallback.get(key) ?? '').replace(/\{([^{}]*)\}/g,
      (match, id) => Object.hasOwn(fields, id) ? String(fields[id]) : match);
  }
  function parse(source) {
    const out = new Map();
    for (const [index, raw] of source.replace(/^\uFEFF+/, '').split(/\r?\n/).entries()) {
      const row = raw.trim();
      if (!row || row.startsWith('#')) continue;
      const eq = row.indexOf('=');
      const key = row.substring(0, eq).trim();
      const value = row.substring(eq + 1).trim();
      if (!/^[a-z0-9_.]+$/.test(key) || !value || value.includes('\0') || out.has(key)) {
        throw Error(text('web.invalid_language', {line:index+1}));
      }
      out.set(key, value);
    }
    return out;
  }
  function applyStaticText() {
    for (const [source, attribute] of [['text',null],['title','title'],['aria','aria-label']]) {
      for (const element of document.querySelectorAll('[data-'+source+']')) {
        const label = text(element.dataset[source]);
        if (!label) continue;
        if (attribute) element.setAttribute(attribute,label);
        else element.textContent = label;
      }
    }
  }
  function tag(catalog) {
    const lang = catalog.get('meta.language');
    if (!lang) return catalog.size ? 'und' : 'en';
    try { return Intl.getCanonicalLocales(lang)[0] || 'und'; }
    catch { return 'und'; }
  }
  let preferenceProblem = '';
  function apply(source) {
    const parsed = parse(source);
    if (new TextEncoder().encode(source).length > maxLanguageBytes) {
      throw Error(text('web.language_size'));
    }
    selectLanguage?.(source);
    overrides = parsed;
    document.documentElement.lang = tag(parsed);
    applyStaticText();
    for (const callback of languageChanged) callback(source);
  }
  function onLanguage(callback) { languageChanged.add(callback); }
  function preferenceStatus(message) { byId('preferenceStatus').textContent = message; }

  async function preferences(setLanguage, changed) {
    selectLanguage = setLanguage;
    onLanguage(changed);
    let source = '';
    try {
      source = localStorage.getItem(preference) ?? '';
    } catch {}
    try { apply(source); }
    catch (error) {
      apply('');
      preferenceProblem = text('web.language_invalid_saved',{error:detail(error)});
    }
    if (preferenceProblem) preferenceStatus(preferenceProblem);
    byId('localeImport').onclick = () => byId('localeFile').click();
    byId('localeFile').onchange = async event => {
      const file = event.target.files[0];
      event.target.value = '';
      if (!file) return;
      try {
        if (file.size > maxLanguageBytes) throw Error(text('web.language_size'));
        const source = new TextDecoder('utf-8',{fatal:true}).decode(await file.arrayBuffer());
        apply(source);
        try { localStorage.setItem(preference,source); }
        catch (error) {
          preferenceStatus(text('notice.preference_not_saved',{error:detail(error)}));
          return;
        }
        preferenceStatus(text('web.language_applied'));
      } catch (error) {
        preferenceStatus(text('web.language_rejected',{error:detail(error)}));
      }
    };
    byId('localeReset').onclick = () => {
      apply('');
      try { localStorage.removeItem(preference); }
      catch (error) { preferenceStatus(text('notice.preference_not_saved',{error:detail(error)})); return; }
      preferenceStatus(text('web.language_applied'));
    };
  }
  try {
    for (const [key,value] of parse(globalThis.openWormsEnglish ?? '')) fallback.set(key,value);
    apply(localStorage.getItem(preference) ?? '');
  } catch (error) {
    apply('');
    preferenceProblem = text('web.language_invalid_saved',{error:detail(error)});
  }
  globalThis.openWormsLocale = Object.freeze({text, detail, preferences, onLanguage, preferenceStatus});
  function startupFailed(error) {
    byId('error').textContent = text('web.bootstrap_failed',{error:detail(error)});
    byId('state').textContent = text('web.stopped') || 'Stopped';
    byId('settings').hidden = false;
    byId('gear').setAttribute('aria-expanded','true');
  }
  if (typeof globalThis.openWormsEnglish !== 'string' || !fallback.has('web.open')) {
    startupFailed('The default language catalog could not be loaded.');
    return;
  }
  import('./viewer.js').then(module => module.start()).catch(startupFailed);
})();
