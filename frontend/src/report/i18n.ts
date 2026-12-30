import type { Block, ReportDoc, Table } from './build';

export type ReportLanguage = 'en' | 'ru';

const RU: Record<string, string> = {
  'Transfers between networks': 'Переводы между сетями',
  'Other network': 'Другая сеть',
  'Address on the other side': 'Адрес на другой стороне',
  'Other side': 'Вторая сторона',
  'Order number': 'Номер заявки',
  'Transaction': 'Транзакция',
  'Transaction on the other side': 'Транзакция на другой стороне',
  'Went to another network': 'Ушло в другую сеть',
  'Came from another network': 'Пришло из другой сети',
  'Found by the order number': 'Найдена по номеру заявки',
  'Not linked, the trace stops here': 'Не связана, трассировка здесь останавливается',
  'Both sides are joined only by the order number of the bridge.': 'Стороны связаны только по номеру заявки моста.',
  'Case status': 'Статус дела',
  'Responsible': 'Ответственный',
  'Due date': 'Срок',
  'Outcome': 'Итог',
  'New case': 'Новое',
  'In progress': 'В работе',
  'On hold': 'На паузе',
  'Closed': 'Закрыто',
  'No unresolved questions.': 'Нерешённых вопросов нет.',
  'Unresolved questions': 'Нерешённые вопросы',
  'Author': 'Автор',
  'About': 'О чём',
  'Question': 'Вопрос',
  'Case activity log': 'Журнал действий по делу',
  'Who': 'Кто',
  'Action': 'Действие',
  'Subject': 'Предмет',
  'Details': 'Подробности',
  'Only the latest entries of the log are here.': 'Здесь только последние записи журнала.',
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
  'Transfers not in the value': 'Переводов вне оценки',
  'Loss estimate': 'Оценка ущерба',
  'The chosen addresses are treated as the victims. Counted: what left them for outside addresses, less what those same recipients sent back afterwards. Transfers between the chosen addresses are not counted, so nothing is counted twice. Payments for goods, exchange deposits and swaps look the same on chain: check the list before calling the result a loss.':
    'Выбранные адреса считаются пострадавшими. Учтено то, что ушло с них на внешние адреса, за вычетом того, что те же получатели потом вернули. Переводы между выбранными адресами не учитываются, поэтому двойного счёта нет. Оплата товаров, пополнение биржи и обмены в блокчейне выглядят так же: проверьте список, прежде чем называть результат ущербом.',
  'Net outflow at the time of the transactions': 'Чистый отток по ценам на момент транзакций',
  "Net outflow at today's price": 'Чистый отток по сегодняшней цене',
  'Net outflow per asset': 'Чистый отток по активам',
  'Net outflow per address': 'Чистый отток по адресам',
  'Sent outside': 'Ушло наружу',
  'Returned by recipients': 'Возвращено получателями',
  'Transfers out': 'Исходящих',
  'Transfers back': 'Возвратов',
  'Price, USD': 'Цена, USD',
  'Price and rate sources': 'Источники цены и курса',
  'Estimate note': 'Примечание к оценке',
  'Price sources': 'Источники цен',
  'Rate sources': 'Источники курсов',
  'Rate set by the author': 'Курс, заданный автором',
  'Values fixed at': 'Оценка зафиксирована',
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
  'Risk and exposure': 'Риск и связи с сервисами',
  'Risk findings': 'Найденные риски',
  'The balances before the block range are not known for some addresses, so the shares are an upper limit.': 'У части адресов неизвестен баланс до начала диапазона, поэтому доли — верхняя граница.',
  'The block range has gaps, so the shares may be off.': 'В диапазоне блоков есть пропуски, доли могут быть неточными.',
  'Risk rules': 'Правила риска',
  'Traced addresses': 'Отслеживаемые адреса',
  'Counting method': 'Способ расчёта',
  'No rule fired. This covers only the traced part and does not mean the funds are clean.': 'Ни одно правило не сработало. Это относится только к прослеженной части и не значит, что средства чистые.',
  'Finding': 'Что найдено',
  'Direction': 'Направление',
  'Share': 'Доля',
  'Nearest, hops': 'Ближайший, шагов',
  'Sources': 'Источники',
  'Exposure by category': 'Доли по категориям',
  'Category': 'Категория',
  'Of it directly': 'Из них напрямую',
};

const RU_VALUES: Record<string, string> = {
  wallet: 'кошелёк',
  contract: 'контракт',
  yes: 'да',
  ok: 'успешно',
  failed: 'ошибка',
  analyst: 'аналитик',
  warning: 'предупреждение',
  provider: 'провайдер',
  unattributed: 'без entity',
  'low confidence, not in totals': 'ненадёжная цена, не в итогах',
  'no prices for this chain': 'для этой сети нет цен',
  'no price': 'нет цены',
  'token decimals unknown': 'неизвестно число знаков токена',
  'no exchange rate': 'нет курса',
  'price source did not answer': 'источник цен не ответил',
  'amount too large': 'слишком большая сумма',
  'hidden from you': 'скрыто от вас',
  'hidden, sensitive': 'скрыто, чувствительные данные',
  'not rated': 'не оценён',
  native: 'нативный',
  token: 'токен',
  swap: 'обмен',
  call: 'вызов',
  approval: 'разрешение',
  system: 'системная операция',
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
  'Direct dealings with an illicit address': 'Прямые операции с незаконным адресом',
  'At least 5% linked to illicit addresses': 'Не меньше 5% связано с незаконными адресами',
  'At least 5% through a mixer within three hops': 'Не меньше 5% через миксер в пределах трёх шагов',
  'A mixer on the trace': 'Миксер на пути средств',
  'At least 25% through gambling or P2P exchange': 'Не меньше 25% через азартные игры или P2P-обменники',
  'Direct dealings with a sanctioned address': 'Прямые операции с адресом под санкциями',
  'Sanctioned address further along the trace': 'Адрес под санкциями дальше по цепочке',
  'Address frozen by the token issuer': 'Адрес, замороженный эмитентом токена',
  'No risk': 'Риска нет',
  'Low risk': 'Низкий риск',
  'Medium risk': 'Средний риск',
  'High risk': 'Высокий риск',
  'Severe risk': 'Критический риск',
  'Where the funds went': 'Куда ушли средства',
  'Where the funds came from': 'Откуда пришли средства',
  'No label': 'Без метки',
  'Sanctioned': 'Под санкциями',
  'Frozen by the issuer': 'Заморожен эмитентом',
  'P2P exchange': 'P2P-обменник',
  'Payment service': 'Платёжный сервис',
  'Illicit': 'Незаконная деятельность',
  'Scam': 'Мошенничество',
  'Stolen funds': 'Похищенные средства',
  'Ransomware': 'Вымогатели',
  'Darknet market': 'Даркнет-рынок',
  'Gambling': 'Азартные игры',
  'Mixer': 'Миксер',
  'Not traced': 'Не прослежено',
  'Pro rata': 'Пропорционально',
  'Exchange': 'Биржа',
  'Bridge': 'Мост',
};

const RU_VALUE_TITLES: Record<string, string> = {
  'Estimated value': 'Оценка',
  "Value at today's price": 'По сегодняшней цене',
  'Rate per USD': 'Курс за 1 USD',
  'Value in': 'Оценка входящих',
  'Value out': 'Оценка исходящих',
  'Value within': 'Оценка внутри набора',
  'Value back': 'Оценка возвратов',
  'Net value': 'Чистая оценка',
  "Net value at today's price": 'Чистая оценка по сегодняшней цене',
};

const RU_PATTERNS: Array<[RegExp, (...parts: string[]) => string]> = [
  [/^(.+), ([A-Z]{3})$/, (title, currency) => `${RU_VALUE_TITLES[title] ?? title}, ${currency}`],
  [/^Values in ([A-Z]{3}) are estimates: .*$/, (currency) => `Суммы в ${currency} оценочные: количество умножено на рыночную цену в USD, ближайшую к моменту транзакции, и на курс того дня. Если в этот день курс не публиковался, взят последний предыдущий. Цены усреднены по биржам и могут отличаться от цены конкретной сделки. Переводы без цены или с ненадёжной ценой посчитаны отдельно и в итоги не входят.`],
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

const VALUE_COLUMNS = new Set(['Estimate note', 'Facts it rests on', 'Matching data', 'Kind', 'Root', 'Status', 'Type', 'Relation', 'Risk', 'Role', 'Path', 'Method', 'Taint', 'Basis', 'Shared value', 'Finding', 'Direction', 'Category']);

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
