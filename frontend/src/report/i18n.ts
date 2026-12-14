import type { Block, ReportDoc, Table } from './build';

export type ReportLanguage = 'en' | 'ru';

const RU: Record<string, string> = {
  Report: 'Отчёт',
  'Investigation report': 'Отчёт о расследовании',
  Graph: 'Граф',
  'Canvas snapshot': 'Снимок канваса',
  Overview: 'Обзор',
  Chain: 'Сеть',
  Unknown: 'Неизвестно',
  Blocks: 'Блоки',
  'Activity window': 'Период активности',
  'Addresses on the canvas': 'Адресов на канвасе',
  'Addresses in this report': 'Адресов в отчёте',
  'Transactions on the canvas': 'Транзакций на канвасе',
  'Transfers in this report': 'Переводов в отчёте',
  'Entities among the addresses': 'Entity среди адресов',
  'Failed transactions on the canvas': 'Неуспешных транзакций на канвасе',
  'Totals per asset': 'Итоги по активам',
  Asset: 'Актив',
  'Asset id': 'Идентификатор актива',
  Transfers: 'Переводы',
  'Into the set': 'Входящие в набор',
  'Out of the set': 'Исходящие из набора',
  'Within the set': 'Внутри набора',
  'Only transfers between the chosen addresses are counted, so every amount is internal.':
    'Учтены только переводы между выбранными адресами, поэтому все суммы внутренние.',
  Addresses: 'Адреса',
  Address: 'Адрес',
  Labels: 'Метки',
  Label: 'Метка',
  Entity: 'Entity',
  Entities: 'Entity',
  Role: 'Роль',
  Kind: 'Тип',
  Root: 'Корень',
  Depth: 'Глубина',
  'Tx in': 'Тр. вх.',
  'Tx out': 'Тр. исх.',
  Received: 'Получено',
  Sent: 'Отправлено',
  Net: 'Сальдо',
  Counterparties: 'Контрагенты',
  'First seen': 'Впервые',
  'Last seen': 'Последний раз',
  Tags: 'Теги',
  Taint: 'Taint',
  Groups: 'Группы',
  'Received, sent and counts cover all the transactions on the canvas, not only the filtered ones.':
    'Получено, отправлено и счётчики считаются по всем транзакциям канваса, а не только по отфильтрованным.',
  'Aggregated by entity': 'Агрегация по entity',
  Risk: 'Риск',
  'Transfers inside one entity are left out.': 'Переводы внутри одной entity не учитываются.',
  'Flows between entities': 'Потоки между entity',
  From: 'Откуда',
  To: 'Куда',
  Amount: 'Сумма',
  Period: 'Период',
  'Outside counterparties': 'Внешние контрагенты',
  Volume: 'Объём',
  'Activity over time': 'Активность во времени',
  'Transfers aggregated per pair': 'Переводы по парам адресов',
  'Transfers per pair': 'Переводы по парам',
  'From entity': 'Entity отправителя',
  'To entity': 'Entity получателя',
  Time: 'Время',
  Block: 'Блок',
  'Tx hash': 'Хеш транзакции',
  Type: 'Вид',
  Status: 'Статус',
  'Visibility scope': 'Область видимости',
  'Shared with teams': 'Открыто командам',
  Categories: 'Категории',
  Aliases: 'Другие имена',
  'Parent entity': 'Родительская entity',
  Jurisdiction: 'Юрисдикция',
  Website: 'Сайт',
  Description: 'Описание',
  Path: 'Путь',
  Method: 'Метод',
  Source: 'Источник',
  Confidence: 'Уверенность',
  Evidence: 'Обоснование',
  Field: 'Поле',
  Value: 'Значение',
  Observed: 'Наблюдалось',
  Relation: 'Связь',
  Valid: 'Действует',
  'Tainted in': 'Получено taint',
  Held: 'Удерживается',
  'Passed on': 'Передано дальше',
  Step: 'Шаг',
  'Canvas groups': 'Группы канваса',
  Group: 'Группа',
  'In this report': 'В отчёте',
  Transactions: 'Транзакции',
  'Method and sources': 'Методика и источники',
  'Entity attribution comes from the registry: direct attributions, cluster attributions and propagation along clusters. Each attribution and fact carries its own method, source and confidence.':
    'Принадлежность адресов к entity берётся из реестра: прямые атрибуции, атрибуции кластеров и распространение по кластерам. У каждой атрибуции и факта свой метод, источник и уверенность.',
  'Label sources': 'Источники меток',
  Heuristics: 'Эвристики',
  'Sensitive data': 'Чувствительные данные',
  included: 'включены',
  'left out (sensitive and unregistered facts, evidence behind attributions and facts)': 'исключены (чувствительные и незарегистрированные факты, обоснования атрибуций и фактов)',
  'Graph of the addresses in this report': 'Граф адресов из отчёта',
  'Relations between entities': 'Связи между entity',
  'Each relation was recorded by an analyst, a provider or a heuristic. The basis columns say how it was established and what it rests on: the facts the author pointed to, the identity data both entities share, and the written evidence.':
    'Каждую связь записал аналитик, провайдер данных или эвристика. Колонки основания показывают, как связь установлена и на чём она основана: факты, на которые указал автор, совпадающие данные обеих entity и письменное обоснование.',
  'Facts it rests on': 'Факты-основания',
  'Matching data': 'Совпадающие данные',
  Basis: 'Основание',
  Recorded: 'Записана',
  'Links from shared identity data': 'Совпадения в идентификационных данных',
  'These entities carry the same value in an identity field. This is a lead, not a recorded relation.':
    'У этих entity совпадает значение в одном из полей идентификации. Это зацепка, а не записанная связь.',
  'Shared value': 'Совпадающее значение',
  none: 'нет',
  Case: 'Дело',
  'Prepared by': 'Подготовил',
  Canvas: 'Канвас',
  Generated: 'Сформирован',
  CONFIDENTIAL: 'КОНФИДЕНЦИАЛЬНО',
  RESTRICTED: 'ОГРАНИЧЕННЫЙ ДОСТУП',
  Contents: 'Содержание',
  Summary: 'Краткое изложение',
  Page: 'Стр.',
};

const RU_VALUES: Record<string, string> = {
  wallet: 'кошелёк',
  contract: 'контракт',
  yes: 'да',
  ok: 'успешно',
  failed: 'ошибка',
  analyst: 'аналитик',
  provider: 'провайдер',
  unattributed: 'без entity',
  'hidden from you': 'скрыто от вас',
  'hidden, sensitive': 'скрыто, чувствительные данные',
  'not rated': 'не оценён',
  native: 'нативный',
  token: 'токен',
  swap: 'обмен',
  call: 'вызов',
  deployment: 'деплой',
  Organization: 'Организация',
  Person: 'Человек',
  Protocol: 'Протокол',
  'Unknown actor': 'Неизвестный участник',
  'member of': 'участник',
  'founder of': 'основатель',
  'owner of': 'владелец',
  controls: 'контролирует',
  'alias of': 'псевдоним',
  'same as': 'то же, что',
  'associated with': 'связан с',
  none: 'нет',
  low: 'низкий',
  medium: 'средний',
  high: 'высокий',
  severe: 'критический',
  direct: 'прямая',
  cluster: 'кластер',
  propagation: 'распространение',
  deposit: 'депозит',
  hot_wallet: 'горячий кошелёк',
  cold_wallet: 'холодный кошелёк',
  sweeper: 'свипер',
  withdrawal: 'вывод',
  personal: 'личный',
  unknown: 'неизвестно',
  manual: 'вручную',
  heuristic: 'эвристика',
  osint: 'OSINT',
  partner: 'партнёр',
  law_enforcement: 'правоохранительные органы',
  sanctions_list: 'санкционный список',
  direct_test_tx: 'тестовая транзакция',
  global: 'глобально',
  user: 'личное',
  team: 'команда',
  seed: 'источник',
  origin: 'происхождение',
  holder: 'держатель',
  sink: 'сток',
  transit: 'транзит',
  touched: 'затронут',
};

const RU_PATTERNS: Array<[RegExp, (...parts: string[]) => string]> = [
  [/^(\d+) values of sensitive fields are hidden\.$/, (n) => `Скрыто значений чувствительных полей: ${n}.`],
  [/^(\d+) entities\.$/, (n) => `Entity в отчёте: ${n}.`],
  [/^Top (\d+) outside counterparties$/, (n) => `Топ-${n} внешних контрагентов`],
  [/^Showing the first (\d+) of (\d+) transfers\.$/, (a, b) => `Показаны первые ${a} из ${b} переводов.`],
  [/^(\d+) sensitive facts are left out\.$/, (n) => `Чувствительных фактов исключено: ${n}.`],
  [/^Activity per day \(UTC\)$/, () => 'Активность по дням (UTC)'],
  [/^Activity per week \(from Monday, UTC\)$/, () => 'Активность по неделям (с понедельника, UTC)'],
  [/^Activity per month \(UTC\)$/, () => 'Активность по месяцам (UTC)'],
  [/^(.*): addresses$/, (name) => `${name}: адреса`],
  [/^(.*): facts$/, (name) => `${name}: факты`],
  [/^(.*): relations$/, (name) => `${name}: связи`],
  [/^(\d+) of (\d+) \(limit\)(.*)$/, (a, b, rest) => `${a} из ${b} (ограничение)${translateRest(rest)}`],
  [/^(\d+), (\d+) requested addresses are not on the canvas$/, (a, b) => `${a}, ещё ${b} запрошенных адресов нет на канвасе`],
  [/^(.*) \(you\)$/, (name) => `${name} (вы)`],
  [
    /^Transactions come from (.*) blocks (\d+)–(\d+) as loaded on the canvas\. Amounts are exact on-chain values in each asset's own units, rounded to (.*) for display\. Times are (.*)\.$/,
    (chain, from, to, precision, zone) => {
      const rounded = precision === 'full precision' ? 'полной точности' : precision.replace(/^(\d+) decimals$/, '$1 знаков после запятой');
      const tz = zone === 'in UTC' ? 'в UTC' : 'в часовом поясе читателя';
      return `Транзакции взяты из сети ${chain === 'the chain' ? '' : chain} в блоках ${from}–${to}, как они загружены на канвас. Суммы точные, в единицах каждого актива, при показе округлены до ${rounded}. Время указано ${tz}.`;
    },
  ],
];

function translateRest(rest: string): string {
  const match = rest.match(/^, (\d+) requested addresses are not on the canvas$/);
  return match ? `, ещё ${match[1]} запрошенных адресов нет на канвасе` : rest;
}

export function translate(text: string, language: ReportLanguage): string {
  if (language === 'en' || !text) return text;
  const exact = RU[text];
  if (exact) return exact;
  for (const [pattern, build] of RU_PATTERNS) {
    const match = text.match(pattern);
    if (match) return build(...match.slice(1));
  }
  return text;
}

function translateValue(text: string, language: ReportLanguage): string {
  if (language === 'en' || !text) return text;
  if (RU_VALUES[text]) return RU_VALUES[text];
  const role = text.match(/^(\w+) via (\w+)$/);
  if (role) return `${RU_VALUES[role[1]] ?? role[1]} через ${RU_VALUES[role[2]] ?? role[2]}`;
  const same = text.match(/^Same (.+)$/);
  if (same) return `Совпадает: ${same[1]}`;
  const taint = text.match(/^(\w+) · step (-?\d+)$/);
  if (taint) return `${RU_VALUES[taint[1]] ?? taint[1]} · шаг ${taint[2]}`;
  if (text.includes(': hidden')) return text.replace(/: (hidden, sensitive|hidden from you)(?=;|$)/g, (_, marker: string) => `: ${RU_VALUES[marker] ?? marker}`);
  return text;
}

const VALUE_COLUMNS = new Set(['Facts it rests on', 'Matching data', 'Kind', 'Root', 'Status', 'Type', 'Relation', 'Risk', 'Role', 'Path', 'Method', 'Taint', 'Basis', 'Shared value']);

function localizeTable(table: Table, language: ReportLanguage): Table {
  const translatable = table.columns.map((column) => VALUE_COLUMNS.has(column));
  return {
    ...table,
    title: translate(table.title, language),
    note: table.note ? translate(table.note, language) : undefined,
    columns: table.columns.map((column) => translate(column, language)),
    raw: table.raw.map((row) => Object.fromEntries(Object.entries(row).map(([key, value]) => [translate(key, language), value]))),
    rows: table.rows.map((row) => row.map((cell, index) => (translatable[index] ? translateValue(cell, language) : cell))),
  };
}

function localizeBlock(block: Block, language: ReportLanguage): Block {
  switch (block.kind) {
    case 'text':
      return { kind: 'text', text: translate(block.text, language) };
    case 'kv':
      return { kind: 'kv', rows: block.rows.map(([key, value]) => [translate(key, language), translateValue(translate(value, language), language)]) };
    case 'table':
      return { kind: 'table', table: localizeTable(block.table, language) };
    case 'image':
      return { ...block, alt: translate(block.alt, language) };
  }
}

export function localize(doc: ReportDoc, language: ReportLanguage): ReportDoc {
  if (language === 'en') return doc;
  return {
    ...doc,
    title: doc.title,
    classification: translate(doc.classification, language),
    meta: doc.meta.map(([key, value]) => [translate(key, language), value]),
    sections: doc.sections.map((section) => ({
      ...section,
      title: translate(section.title, language),
      blocks: section.blocks.map((block) => localizeBlock(block, language)),
    })),
  };
}
