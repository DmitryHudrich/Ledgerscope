import type { Block, ReportDoc, Section, Table } from './build';
import { translate } from './i18n';
import type { ReportOptions } from './options';

const escapeHtml = (text: string) => text
  .replace(/&/g, '&amp;')
  .replace(/</g, '&lt;')
  .replace(/>/g, '&gt;')
  .replace(/"/g, '&quot;')
  .replace(/'/g, '&#39;');

const FONT_PX: Record<ReportOptions['fontSize'], number> = { small: 9.5, normal: 11, large: 12.5 };

const blank = (cell: string) => cell.trim() === '' || cell === '—';

function visibleTable(table: Table): Table {
  if (table.rows.length === 0) return table;
  const keep = table.columns.map((_, index) => index === 0 || table.rows.some((row) => !blank(row[index] ?? '')));
  if (keep.every(Boolean)) return table;
  const pick = <T,>(items: T[]) => items.filter((_, index) => keep[index]);
  return { ...table, columns: pick(table.columns), numeric: pick(table.numeric), nowrap: pick(table.nowrap), rows: table.rows.map(pick) };
}

function htmlTable(full: Table): string {
  const table = visibleTable(full);
  const cls = (index: number) => {
    const names = [table.numeric[index] ? 'num' : '', table.nowrap[index] ? 'nw' : ''].filter(Boolean).join(' ');
    return names ? ` class="${names}"` : '';
  };
  const head = table.columns.map((column, index) => `<th${cls(index)}>${escapeHtml(column)}</th>`).join('');
  const body = table.rows.length === 0
    ? `<tr><td colspan="${table.columns.length}" class="empty">—</td></tr>`
    : table.rows.map((row) => `<tr>${row.map((cell, index) => `<td${cls(index)}>${cellHtml(cell)}</td>`).join('')}</tr>`).join('');
  const note = table.note ? `<p class="note">${escapeHtml(table.note)}</p>` : '';
  const wide = table.columns.length > 7 ? ' wide' : '';
  return `<div class="grid${wide}"><table><thead><tr>${head}</tr></thead><tbody>${body}</tbody></table>${note}</div>`;
}

function cellHtml(cell: string): string {
  if (cell.includes('; ')) return cell.split('; ').map((part) => `<span class="line">${escapeHtml(part)}</span>`).join('');
  return cell.length <= 40 ? `<span class="item">${escapeHtml(cell)}</span>` : escapeHtml(cell);
}

function htmlBlock(block: Block): string {
  switch (block.kind) {
    case 'text':
      return `<p>${escapeHtml(block.text)}</p>`;
    case 'kv':
      return `<dl>${block.rows.map(([key, value]) => `<dt>${escapeHtml(key)}</dt><dd>${escapeHtml(value)}</dd>`).join('')}</dl>`;
    case 'table':
      return htmlTable(block.table);
    case 'image':
      return block.src.startsWith('data:image/png;base64,')
        ? `<figure><img src="${block.src}" alt="${escapeHtml(block.alt)}"></figure>`
        : '';
  }
}

function htmlSection(section: Section): string {
  const tag = section.level === 1 ? 'h2' : 'h3';
  const wide = section.blocks.some((block) => block.kind === 'table' && block.table.columns.length > 7) ? ' wide' : '';
  return `<section id="${escapeHtml(section.id)}" class="level-${section.level}${wide}"><${tag}>${escapeHtml(section.title)}</${tag}>${section.blocks.map(htmlBlock).join('')}</section>`;
}

const PAPER: Record<ReportOptions['pageSize'], [number, number]> = { A4: [210, 297], Letter: [216, 279], Legal: [216, 356] };

export function renderHtml(doc: ReportDoc): string {
  const o = doc.options;
  const t = (text: string) => translate(text, o.language);
  const [short, long] = PAPER[o.pageSize];
  const portrait = o.orientation === 'portrait';
  const font = FONT_PX[o.fontSize];
  const mark = doc.classification ? `<div class="mark">${escapeHtml(doc.classification)}</div>` : '';
  const meta = `<dl class="meta">${doc.meta.map(([key, value]) => `<dt>${escapeHtml(key)}</dt><dd>${escapeHtml(value)}</dd>`).join('')}</dl>`;
  const heading = `${mark}<h1>${escapeHtml(doc.title)}</h1>${doc.subtitle ? `<p class="subtitle">${escapeHtml(doc.subtitle)}</p>` : ''}${meta}`;
  const cover = o.cover ? `<header class="cover">${heading}</header>` : `<header class="plain">${heading}</header>`;
  const toc = o.toc && doc.sections.length > 1
    ? `<nav class="toc"><h2>${escapeHtml(t('Contents'))}</h2><ol>${doc.sections.map((section) => `<li class="level-${section.level}"><a href="#${escapeHtml(section.id)}">${escapeHtml(section.title)}</a></li>`).join('')}</ol></nav>`
    : '';
  const summary = doc.summary.trim()
    ? `<section class="summary"><h2>${escapeHtml(t('Summary'))}</h2>${doc.summary.trim().split(/\n{2,}/).map((part) => `<p>${escapeHtml(part).replace(/\n/g, '<br>')}</p>`).join('')}</section>`
    : '';
  const css = (text: string) => `"${text.replace(/["\\]/g, '').replace(/[\r\n]+/g, ' ')}"`;
  const running = doc.classification ? css(doc.classification) : '""';
  const pageLabel = css(`${t('Page')} `);
  return `<!DOCTYPE html>
<html lang="${o.language}">
<head>
<meta charset="utf-8">
<title>${escapeHtml(doc.title)}</title>
<style>
@page {
  size: ${portrait ? `${short}mm ${long}mm` : `${long}mm ${short}mm`};${portrait ? '' : '\n  page-orientation: rotate-left;'}
  margin: 15mm 13mm 16mm;
  @top-left { content: ""; }
  @top-center { content: ""; }
  @top-right { content: ${running}; font: 7.5pt sans-serif; letter-spacing: .1em; color: #b42318; }
  @bottom-left { content: ""; }
  @bottom-center { content: ""; }
  @bottom-right { content: ${pageLabel} counter(page); font: 7.5pt sans-serif; color: #6b7280; }
}
@page wide { size: ${long}mm ${short}mm; page-orientation: rotate-left; }
* { box-sizing: border-box; }
html { -webkit-print-color-adjust: exact; print-color-adjust: exact; }
body { font: ${font}px/1.5 "Segoe UI", Roboto, "Helvetica Neue", Arial, "Noto Sans", sans-serif; color: #15171c; margin: 0; background: #fff; hyphens: manual; overflow-wrap: normal; word-break: normal; }
h1 { font-size: 2.1em; line-height: 1.2; margin: 0 0 .3em; }
h2 { font-size: 1.4em; line-height: 1.25; margin: 1.5em 0 .55em; padding-bottom: .25em; border-bottom: 2px solid #15171c; break-after: avoid; }
h3 { font-size: 1.15em; margin: 1.3em 0 .45em; break-after: avoid; }
p { margin: .45em 0; max-width: 60em; }
.subtitle { font-size: 1.2em; color: #4a5160; margin-top: 0; }
.mark { display: inline-block; border: 1.5px solid #b42318; color: #b42318; font-weight: 700; letter-spacing: .12em; padding: 2px 10px; margin-bottom: 18px; font-size: .9em; }
.cover { min-height: 200mm; display: flex; flex-direction: column; justify-content: center; break-after: page; }
.plain { margin-bottom: 1.5em; }
dl { display: grid; grid-template-columns: max-content minmax(0, 1fr); gap: 4px 20px; margin: .6em 0; }
dt { color: #4a5160; white-space: nowrap; }
dd { margin: 0; }
.meta { margin-top: 2em; }
.toc { break-after: page; }
.toc ol { list-style: none; padding: 0; margin: 0; }
.toc li { padding: 3px 0; border-bottom: 1px dotted #d5d8de; }
.toc li.level-2 { padding-left: 1.6em; color: #4a5160; }
.toc a { color: inherit; text-decoration: none; }
.grid { margin: .5em 0 .9em; }
table.data, .grid table { width: 100%; border-collapse: collapse; font-size: .93em; }
.grid thead { display: table-header-group; }
.grid tr { break-inside: avoid; }
.grid th { text-align: left; font-weight: 600; background: #eef0f3; border-bottom: 1.5px solid #c6cad2; padding: 5px 7px; white-space: nowrap; vertical-align: bottom; }
.grid td { border-bottom: 1px solid #e2e4e9; padding: 4px 7px; vertical-align: top; }
.grid tbody tr:nth-child(even) td { background: #fafbfc; }
.nw { white-space: nowrap; }
.num { text-align: right; font-variant-numeric: tabular-nums; }
.item { white-space: nowrap; }
.line { display: block; white-space: nowrap; }
td.empty { color: #8a909c; text-align: center; }
.note { color: #5a6170; font-size: .9em; font-style: italic; }
figure { margin: .5em 0; text-align: center; break-inside: avoid; }
figure img { max-width: 100%; max-height: 165mm; border: 1px solid #e2e4e9; }
section.wide { page: wide; }
section.wide .grid table { font-size: .86em; }
@media screen {
  body { background: #f3f4f6; }
  main { max-width: 1240px; margin: 24px auto; padding: 32px 40px; background: #fff; box-shadow: 0 1px 4px rgba(0,0,0,.12); }
  .grid { overflow-x: auto; }
  .cover { min-height: 0; padding: 40px 0; }
}
</style>
</head>
<body>
<main>
${cover}
${toc}
${summary}
${doc.sections.map(htmlSection).join('\n')}
</main>
</body>
</html>`;
}

const md = (text: string) => text.replace(/\|/g, '\\|').replace(/\n/g, ' ');

export function renderMarkdown(doc: ReportDoc): string {
  const o = doc.options;
  const t = (text: string) => translate(text, o.language);
  const lines: string[] = [];
  if (doc.classification) lines.push(`**${doc.classification}**`, '');
  lines.push(`# ${doc.title}`, '');
  if (doc.subtitle) lines.push(`_${doc.subtitle}_`, '');
  for (const [key, value] of doc.meta) lines.push(`- **${key}:** ${value}`);
  lines.push('');
  if (o.toc && doc.sections.length > 1) {
    lines.push(`## ${t('Contents')}`, '');
    for (const section of doc.sections) lines.push(`${section.level === 2 ? '  ' : ''}- [${section.title}](#${section.id})`);
    lines.push('');
  }
  if (doc.summary.trim()) lines.push(`## ${t('Summary')}`, '', doc.summary.trim(), '');
  for (const section of doc.sections) {
    lines.push(`<a id="${section.id}"></a>`, `${section.level === 1 ? '##' : '###'} ${section.title}`, '');
    for (const block of section.blocks) {
      if (block.kind === 'text') lines.push(block.text, '');
      if (block.kind === 'kv') {
        for (const [key, value] of block.rows) lines.push(`- **${key}:** ${value}`);
        lines.push('');
      }
      if (block.kind === 'table') {
        const table = visibleTable(block.table);
        lines.push(`| ${table.columns.map(md).join(' | ')} |`);
        lines.push(`| ${table.numeric.map((numeric) => (numeric ? '---:' : '---')).join(' | ')} |`);
        for (const row of table.rows) lines.push(`| ${row.map(md).join(' | ')} |`);
        lines.push('');
        if (table.note) lines.push(`_${table.note}_`, '');
      }
    }
  }
  return lines.join('\n');
}

function csvCell(value: unknown, delimiter: string): string {
  const text = value === null || value === undefined ? '' : String(value);
  return text.includes(delimiter) || /["\n\r]/.test(text) ? `"${text.replace(/"/g, '""')}"` : text;
}

export function tablesOf(doc: ReportDoc): Table[] {
  return doc.sections.flatMap((section) => section.blocks.flatMap((block) => (block.kind === 'table' ? [block.table] : [])));
}

export function renderCsvTable(table: Table, options: ReportOptions): string {
  const d = options.csvDelimiter;
  const rows = options.jsonRaw
    ? table.raw.map((row) => table.columns.map((_, index) => Object.values(row)[index]))
    : table.rows;
  return [table.columns.map((column) => csvCell(column, d)).join(d), ...rows.map((row) => row.map((cell) => csvCell(cell, d)).join(d))].join('\r\n');
}

export function renderCsv(doc: ReportDoc): Array<{ name: string; content: string }> {
  const o = doc.options;
  const tables = tablesOf(doc);
  if (o.csvLayout === 'separate') return tables.map((table) => ({ name: table.id, content: renderCsvTable(table, o) }));
  return [{
    name: 'report',
    content: tables.map((table) => `${csvCell(table.title, o.csvDelimiter)}\r\n${renderCsvTable(table, o)}`).join('\r\n\r\n'),
  }];
}

export function renderJson(doc: ReportDoc): string {
  const o = doc.options;
  return JSON.stringify({
    kind: 'ledgerscope.report',
    version: 1,
    language: o.language,
    title: doc.title,
    subtitle: doc.subtitle || null,
    classification: doc.classification || null,
    generated_at: doc.generatedAt.toISOString(),
    meta: Object.fromEntries(doc.meta),
    summary: doc.summary || null,
    sensitive_included: o.sensitive,
    sections: doc.sections.map((section) => ({
      id: section.id,
      title: section.title,
      level: section.level,
      text: section.blocks.flatMap((block) => (block.kind === 'text' ? [block.text] : [])),
      facts: Object.fromEntries(section.blocks.flatMap((block) => (block.kind === 'kv' ? block.rows : []))),
      tables: section.blocks.flatMap((block) => (block.kind === 'table'
        ? [{
            id: block.table.id,
            title: block.table.title,
            note: block.table.note ?? null,
            rows: o.jsonRaw
              ? block.table.raw
              : block.table.rows.map((row) => Object.fromEntries(block.table.columns.map((column, index) => [column, row[index]]))),
          }]
        : [])),
    })),
  }, null, 2);
}

export function downloadText(content: string, filename: string, mime: string): void {
  const blob = new Blob([content], { type: mime });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement('a');
  anchor.href = url;
  anchor.download = filename;
  anchor.click();
  window.setTimeout(() => URL.revokeObjectURL(url), 1500);
}

export function printHtml(html: string): Promise<void> {
  return new Promise((resolve, reject) => {
    const frame = document.createElement('iframe');
    frame.setAttribute('sandbox', 'allow-same-origin allow-modals');
    frame.style.position = 'fixed';
    frame.style.right = '0';
    frame.style.bottom = '0';
    frame.style.width = '0';
    frame.style.height = '0';
    frame.style.border = '0';
    frame.onload = () => {
      const view = frame.contentWindow;
      if (!view) {
        frame.remove();
        reject(new Error('The browser did not open the print view'));
        return;
      }
      view.focus();
      view.print();
      window.setTimeout(() => frame.remove(), 60_000);
      resolve();
    };
    frame.srcdoc = html;
    document.body.appendChild(frame);
  });
}

export function fileStem(title: string): string {
  return (title.trim() || 'report').replace(/[^\p{L}\p{N}._-]+/gu, '-').replace(/^-+|-+$/g, '').slice(0, 80) || 'report';
}
