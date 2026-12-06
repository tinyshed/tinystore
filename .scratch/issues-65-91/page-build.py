import json, html, pathlib, sys

src = pathlib.Path(r"D:\dev\projects\tinystore\.scratch\issues-65-91")
out = pathlib.Path(sys.argv[1])
books = [
    ("decisions", "Решения", "DECISIONS.md"),
    ("jobs", "jobs #71–76", "book-jobs.md"),
    ("metrics", "metrics #77–81", "book-metrics.md"),
    ("records", "records #82–84", "book-records.md"),
    ("search", "search #65–68", "book-search.md"),
    ("sql", "sql + тесты #69 #70 #89", "book-sql-testing.md"),
    ("small", "мелочь + CLI #85–91", "book-small.md"),
]
data = {k: (src / f).read_text(encoding="utf-8") for k, _, f in books}
status = {}
sp = src / "status.json"
if sp.exists():
    status = json.loads(sp.read_text(encoding="utf-8"))
rows = [
    ("65", "search", "фича + мелкий баг", "where подзапросом SQL; сообщение «past 8 and 100» говорит, что сломалось; фильтр без n²", "where: { id: sql`select user_id …` }"),
    ("66", "search", "фича", "total: точно до 10 000, дальше atLeast", "total: true → { count, atLeast }"),
    ("67", "search", "фича + мелкий баг", "ключ из нескольких колонок, id попадания '[1,1]'; ошибка без синтаксиса Rust", "key: ['space_id', 'n']"),
    ("68", "search", "почти всё уже есть", "смена полей уже работает под тем же именем; добавляем смену таблицы или ключа рядом и удаление индекса вместе с таблицей", "— (доки)"),
    ("69", "sql", "баг", "в транзакции по проводу лимит 1 MiB вместо 64 MiB; строки пойдут частями", "—"),
    ("70", "sql", "фича + баг Bun", "upsert списком одной командой; TypeError → InvalidError; update остаётся обязательным", "table.upsert(rows, { conflict, update })"),
    ("71", "jobs", "фича", "добавить или привести к вызову, не сдвигая следующий запуск", "queue.upsert(id, value, { every })"),
    ("72", "jobs", "ловушка, `!`", "упавшая джоба больше не держит id неделю", "add(...) → true после провала"),
    ("73", "jobs", "фича", "dedupe на каждый add и по календарю", "dedupe: { calendar: 'day', timeZone }"),
    ("74", "jobs", "фича", "повтор с концом: ttl от последней записи или фиксированный expiresAt", "{ every: '3m', ttl: '14d' }"),
    ("75", "jobs", "фича", "keep на каждый add, '0s' значит не хранить упавшую", "add(v, { keep: '0s' })"),
    ("76", "jobs", "фича + баг", "запуск сейчас; чиним потерю пропущенного запуска при смене расписания", "schedule.runNow()"),
    ("77", "metrics", "фича (ощущается багом)", "чтение само записывает счётчики перед собой, flush не нужен", "—"),
    ("78", "metrics + records", "баг", "SDK молча выкидывали незнакомое поле; теперь отказ с именем поля", "—"),
    ("79", "metrics + records", "фича", "пустые бакеты и локальная дата у календарных", "fill: true, bucket.date"),
    ("80", "metrics", "баг + доки", "обход страниц склеивает разрезанную группу; сумма за диапазон и слияние by уже есть", "—"),
    ("81", "metrics", "баг + фича", "предупреждение о переполнении меток в каждом SDK; свой предел", "maxSeries: 200"),
    ("82", "records", "баг, `!`", "список в where молча ничего не находил; теперь «одно из», not, prefix", "where: { op: ['a', 'b'] }"),
    ("83", "records", "фича, формат", "удаление событий человека; дырки в блоке v5, миграция 0005", "events.delete({ where })"),
    ("84", "records", "фича", "самые большие события по числовому полю; top по сообщению", "events.largest('ms', { limit })"),
    ("85", "locks", "фича", "сколько ждал permit; gauges ожидающих; hold без ключа и breaker отклонены", "permit.waited"),
    ("86", "JS", "фича", "экспорт ms и spelled", "import { ms, spelled }"),
    ("87", "channels", "фича", "сколько подписчиков на ветке; presence позже", "channel.under(x).subscribers()"),
    ("88", "store + cli", "фича, смена дизайна", "встроенный стор слушает локальный сокет для CLI; windows-sys в библиотеку за фичей", "open(dir, { embedded: true, cli: true })"),
    ("89", "store + metrics", "фича + баг Bun", "временный стор для тестов, часы во встроенном, ingest до 100 000", "openTemp({ clock })"),
    ("90", "logger", "мелкий баг", "Error.cause пишется; named и error(unknown) отклонены", "—"),
    ("91", "kv", "фича", "сколько ключей в бакете; в status уже есть за --names", "bucket.count()"),
]


def row(n, e, k, w, c):
    s = status.get(n, "строится")
    return (
        f'<tr><td class="n"><a href="https://github.com/tinyshed/tinystore/issues/{n}">#{n}</a></td>'
        f"<td>{html.escape(e)}</td><td><span class=\"k\">{html.escape(k)}</span></td>"
        f"<td>{html.escape(w)}</td><td><code>{html.escape(c)}</code></td>"
        f'<td><span class="s">{html.escape(s)}</span></td></tr>'
    )


tr = "\n".join(row(*r) for r in rows)
tabs = "".join(f'<button class="tab" data-k="{k}" id="t-{k}">{html.escape(t)}</button>' for k, t, _ in books)
css = """
/* layout: summary table on top, the books below behind tabs */
:root{--bg:#f6f7f9;--fg:#1b1f27;--mut:#5b6474;--line:#dde1e8;--card:#fff;--acc:#2f5bd3;--code:#eef1f6;
--sans:"IBM Plex Sans",system-ui,sans-serif;--mono:"IBM Plex Mono",ui-monospace,monospace}
@media (prefers-color-scheme:dark){:root:not([data-theme="light"]){--bg:#12151b;--fg:#e4e7ee;--mut:#97a0b1;--line:#2a303b;--card:#191d25;--acc:#86a6ff;--code:#222834;color-scheme:dark}}
:root[data-theme="dark"]{--bg:#12151b;--fg:#e4e7ee;--mut:#97a0b1;--line:#2a303b;--card:#191d25;--acc:#86a6ff;--code:#222834;color-scheme:dark}
body{background:var(--bg);color:var(--fg);font:15px/1.55 var(--sans);padding-left:max(16px,env(safe-area-inset-left,0px));padding-right:max(16px,env(safe-area-inset-right,0px));padding-block:24px}
main{max-width:1100px;margin:0 auto;display:grid;gap:20px;min-width:0}
h1{font-size:26px;margin:0;text-wrap:balance} .lead{color:var(--mut);max-width:72ch;margin:0}
.wrap{overflow-x:auto;background:var(--card);border:1px solid var(--line);border-radius:8px}
table{border-collapse:collapse;width:100%;font-size:14px} th,td{text-align:left;padding:8px 10px;border-bottom:1px solid var(--line);vertical-align:top}
th{font-size:12px;letter-spacing:.04em;text-transform:uppercase;color:var(--mut)}
td.n a{color:var(--acc);font-weight:600;text-decoration:none;font-variant-numeric:tabular-nums}
.k,.s{white-space:nowrap;font-size:12px;padding:2px 6px;border-radius:4px;background:var(--code)}
code{font-family:var(--mono);font-size:12.5px} td code{white-space:nowrap}
.tabs{display:flex;flex-wrap:wrap;gap:6px}
.tab{font:inherit;font-size:13px;padding:6px 10px;border:1px solid var(--line);background:var(--card);color:var(--fg);border-radius:6px;cursor:pointer}
.tab[aria-pressed="true"]{border-color:var(--acc);color:var(--acc)} .tab:focus-visible{outline:2px solid var(--acc)}
#book{background:var(--card);border:1px solid var(--line);border-radius:8px;padding:8px 22px;min-width:0}
#book pre{background:var(--code);padding:10px;border-radius:6px;overflow-x:auto}
#book :not(pre)>code{background:var(--code);padding:1px 4px;border-radius:3px}
#book table{display:block;overflow-x:auto} #book h1{font-size:22px}
#book h2{font-size:19px;margin-top:28px;border-top:1px solid var(--line);padding-top:16px}
"""
page = f"""<title>Книги #65–#91</title>
<meta name="claude:viewport-fit-sides" content="cover">
<style>{css}</style>
<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=IBM+Plex+Mono&family=IBM+Plex+Sans:wght@400;600&display=swap">
<main>
<h1>Книги на issues #65–#91</h1>
<p class="lead">27 issues из polylms. На каждое изменение внешнего API есть книга: вызовы на TS, Python, Go и Rust, крайние случаи, контракт. Имена проверили три новичка, поэтому runNow вместо trigger, atLeast вместо exact, а update в upsert остался обязательным. Семь агентов строят по этим книгам; #83 пойдёт после records. Полный текст каждой книги во вкладках ниже.</p>
<div class="wrap"><table><thead><tr><th>Issue</th><th>Где</th><th>Что это</th><th>Что делаем</th><th>Вызов</th><th>Статус</th></tr></thead><tbody>
{tr}
</tbody></table></div>
<div class="tabs">{tabs}</div>
<article id="book"></article>
</main>
<script src="https://cdnjs.cloudflare.com/ajax/libs/marked/12.0.2/marked.min.js"></script>
<script>
const BOOKS={json.dumps(data, ensure_ascii=False)};
function show(k){{document.getElementById('book').innerHTML=marked.parse(BOOKS[k]);
document.querySelectorAll('.tab').forEach(b=>b.setAttribute('aria-pressed',String(b.dataset.k===k)));}}
document.querySelectorAll('.tab').forEach(b=>b.onclick=()=>show(b.dataset.k));
show('decisions');
</script>"""
out.write_text(page, encoding="utf-8")
print(out.stat().st_size)
