import { useSyncExternalStore } from 'react';

import { RU } from './ru';

export type Language = 'en' | 'ru';

export const LANGUAGES: Array<{ id: Language; label: string }> = [
  { id: 'en', label: 'English' },
  { id: 'ru', label: 'Русский' },
];

const STORAGE_KEY = 'ledgerscope.language';

function initial(): Language {
  try {
    const saved = localStorage.getItem(STORAGE_KEY);
    if (saved === 'en' || saved === 'ru') return saved;
  } catch {
    return 'en';
  }
  return typeof navigator !== 'undefined' && navigator.language.toLowerCase().startsWith('ru') ? 'ru' : 'en';
}

let current: Language = initial();
const listeners = new Set<() => void>();

export function language(): Language {
  return current;
}

export function locale(): string {
  return current === 'ru' ? 'ru-RU' : 'en-US';
}

export function setLanguage(next: Language): void {
  if (next === current) return;
  current = next;
  try {
    localStorage.setItem(STORAGE_KEY, next);
  } catch {
    current = next;
  }
  document.documentElement.lang = next;
  listeners.forEach((listener) => listener());
  refresh();
}

export function useLanguage(): Language {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => current,
    () => current,
  );
}

type Rule = { pattern: RegExp; template: string };

const rules: Rule[] = [];
const exact = new Map<string, string>();

function escape(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

for (const [key, value] of Object.entries(RU)) {
  if (key.includes('{}')) {
    const literal = key.split('{}').join('').trim().length;
    const capture = literal < 10 && !key.includes('(') ? '(\\S+)' : '([\\s\\S]*?)';
    const pattern = new RegExp(`^${key.split('{}').map(escape).join(capture)}$`);
    rules.push({ pattern, template: value });
  } else {
    exact.set(key, value);
  }
}
rules.sort((a, b) => b.pattern.source.length - a.pattern.source.length);

function plural(count: number, forms: string[]): string {
  const [one, few, many] = forms;
  const n = Math.abs(count) % 100;
  const last = n % 10;
  if (n > 10 && n < 20) return many ?? few ?? one;
  if (last === 1) return one;
  if (last >= 2 && last <= 4) return few ?? many ?? one;
  return many ?? few ?? one;
}

function fill(template: string, groups: string[]): string {
  return template
    .replace(/\{#(\d+) ([^}]*)\}/g, (_, index: string, forms: string) => {
      const raw = (groups[Number(index) - 1] ?? '').replace(/[^\d-]/g, '');
      const count = raw === '' ? 0 : Number(raw);
      return plural(Number.isFinite(count) ? count : 0, forms.split('|'));
    })
    .replace(/\{(\d+)\}/g, (_, index: string) => groups[Number(index) - 1] ?? '')
    .replace(/\{\}/g, () => groups.shift() ?? '');
}

const memo = new Map<string, string>();

export function translate(text: string): string {
  const hit = memo.get(text);
  if (hit !== undefined) return hit;
  const result = lookup(text);
  if (memo.size > 5000) memo.clear();
  memo.set(text, result);
  return result;
}

function lookup(text: string): string {
  const trimmed = text.trim();
  if (trimmed === '') return text;
  const lead = text.slice(0, text.length - text.trimStart().length);
  const tail = text.slice(text.trimEnd().length);
  const squeezed = trimmed.replace(/\s+/g, ' ');
  const direct = exact.get(squeezed);
  if (direct !== undefined) return lead + direct + tail;
  for (const rule of rules) {
    const match = squeezed.match(rule.pattern);
    if (match) return lead + fill(rule.template, match.slice(1)) + tail;
  }
  return text;
}

export function t(text: string): string {
  return current === 'ru' ? translate(text) : text;
}

const TEXT_SKIP = new Set(['SCRIPT', 'STYLE', 'TEXTAREA', 'CODE', 'PRE', 'CANVAS', 'SVG']);
const ATTRS = ['title', 'aria-label', 'placeholder', 'alt'];

interface Remembered {
  source: string;
  shown: string;
}

const texts = new WeakMap<Node, Remembered>();
const attributes = new WeakMap<Element, Map<string, Remembered>>();
const tracked = new Set<WeakRef<Node>>();
let observer: MutationObserver | null = null;
let busy = false;

function skipped(node: Node): boolean {
  for (let el: Node | null = node; el; el = el.parentNode) {
    if (el instanceof Element && (TEXT_SKIP.has(el.tagName.toUpperCase()) || el.hasAttribute('data-no-i18n'))) return true;
  }
  return false;
}

function applyText(node: Text): void {
  if (skipped(node)) return;
  const value = node.nodeValue ?? '';
  const known = texts.get(node);
  if (known && known.shown === value) {
    const wanted = current === 'ru' ? translate(known.source) : known.source;
    if (wanted !== value) {
      node.nodeValue = wanted;
      known.shown = wanted;
    }
    return;
  }
  const shown = current === 'ru' ? translate(value) : value;
  texts.set(node, { source: value, shown });
  tracked.add(new WeakRef(node));
  if (shown !== value) node.nodeValue = shown;
}

function applyAttribute(el: Element, name: string): void {
  const value = el.getAttribute(name);
  if (value === null || skipped(el)) return;
  let map = attributes.get(el);
  if (!map) {
    map = new Map();
    attributes.set(el, map);
  }
  const known = map.get(name);
  if (known && known.shown === value) {
    const wanted = current === 'ru' ? translate(known.source) : known.source;
    if (wanted !== value) {
      el.setAttribute(name, wanted);
      known.shown = wanted;
    }
    return;
  }
  const shown = current === 'ru' ? translate(value) : value;
  map.set(name, { source: value, shown });
  tracked.add(new WeakRef(el));
  if (shown !== value) el.setAttribute(name, shown);
}

function walk(root: Node): void {
  if (root.nodeType === Node.TEXT_NODE) {
    applyText(root as Text);
    return;
  }
  if (!(root instanceof Element) && !(root instanceof DocumentFragment)) return;
  if (root instanceof Element) {
    if (TEXT_SKIP.has(root.tagName.toUpperCase()) || root.hasAttribute('data-no-i18n')) return;
    for (const name of ATTRS) if (root.hasAttribute(name)) applyAttribute(root, name);
  }
  const iterator = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
  for (let node = iterator.nextNode(); node; node = iterator.nextNode()) {
    if (node.nodeType === Node.TEXT_NODE) applyText(node as Text);
    else {
      const el = node as Element;
      if (TEXT_SKIP.has(el.tagName.toUpperCase())) continue;
      for (const name of ATTRS) if (el.hasAttribute(name)) applyAttribute(el, name);
    }
  }
}

function refresh(): void {
  if (!observer) return;
  busy = true;
  try {
    for (const ref of [...tracked]) {
      const node = ref.deref();
      if (!node || !node.isConnected) {
        tracked.delete(ref);
        continue;
      }
      if (node.nodeType === Node.TEXT_NODE) applyText(node as Text);
      else for (const name of ATTRS) if ((node as Element).hasAttribute(name)) applyAttribute(node as Element, name);
    }
    walk(document.body);
  } finally {
    busy = false;
  }
}

export function installTranslator(): void {
  if (observer || typeof document === 'undefined') return;
  document.documentElement.lang = current;
  observer = new MutationObserver((records) => {
    if (busy) return;
    busy = true;
    try {
      for (const record of records) {
        if (record.type === 'childList') record.addedNodes.forEach((node) => walk(node));
        else if (record.type === 'characterData') applyText(record.target as Text);
        else if (record.type === 'attributes' && record.attributeName) applyAttribute(record.target as Element, record.attributeName);
      }
    } finally {
      busy = false;
    }
  });
  walk(document.body);
  observer.observe(document.body, { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ATTRS });
}
