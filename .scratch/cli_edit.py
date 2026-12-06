"""Pages the command line's metrics read and aggregate: --limit a page, --after the next, {"next"} in JSON."""

import sys

root = sys.argv[1]


def edit(path, pairs):
    full = f"{root}/{path}"
    text = open(full, encoding="utf-8").read()
    for old, new in pairs:
        assert text.count(old) == 1, (path, old[:70], text.count(old))
        text = text.replace(old, new)
    open(full, "w", encoding="utf-8", newline="\n").write(text)


edit(
    "crates/cli/src/window.rs",
    [
        (
            "pub(crate) struct Window {\n    pub(crate) from: SystemTime,\n    pub(crate) to: Option<SystemTime>,\n}\n",
            "pub(crate) struct Window {\n    pub(crate) from: SystemTime,\n    pub(crate) to: Option<SystemTime>,\n"
            "    /// The span before now the range covers, when it ends now: a query\n"
            "    /// asks for it so, and the page after one reads the same query.\n"
            "    pub(crate) since: Option<Duration>,\n}\n",
        ),
        (
            "            (Some(span), None) => Ok(Window { from: now - span, to: None }),\n"
            "            (None, Some(from)) => Ok(Window { from, to }),\n"
            "            (None, None) => Ok(Window { from: to.unwrap_or(now) - since, to }),\n",
            "            (Some(span), None) => Ok(Window { from: now - span, to: None, since: Some(span) }),\n"
            "            (None, Some(from)) => Ok(Window { from, to, since: None }),\n"
            "            (None, None) => Ok(Window { from: to.unwrap_or(now) - since, to, since: to.is_none().then_some(since) }),\n",
        ),
    ],
)

edit(
    "crates/cli/src/metrics.rs",
    [
        (
            "    let series = query_of(&metrics, name, &asked, window)?.read()?.series;\n"
            "    if asked.has(\"--json\") {\n"
            "        return json_samples(&series, most);\n"
            "    }\n"
            "    shown_samples(&series, window, most, gaps)\n}\n",
            "    let page = paged(query_of(&metrics, name, &asked, window)?, &asked, most).read()?;\n"
            "    if asked.has(\"--json\") {\n"
            "        return json_samples(&page.series, page.next.as_deref());\n"
            "    }\n"
            "    shown_samples(&page.series, window, gaps)?;\n"
            "    read_on(\"metrics read\", &format!(\"the first {most} samples\"), page.next.as_deref())\n}\n\n"
            "/// A query read a page of `most` at a time, from `--after` on when given.\n"
            "fn paged(query: Query, asked: &Asked, most: usize) -> Query {\n"
            "    let query = query.limit(most);\n"
            "    match asked.value(\"--after\") {\n"
            "        Some(after) => query.after(&after),\n"
            "        None => query,\n"
            "    }\n}\n\n"
            "/// Says how to read the page after this one, when there is one.\n"
            "fn read_on(command: &str, page: &str, next: Option<&str>) -> Done {\n"
            "    if let Some(next) = next {\n"
            "        asked::say(command, format!(\"{page}; --after {next} reads on\"));\n"
            "    }\n"
            "    Ok(())\n}\n",
        ),
        (
            "fn shown_samples(series: &[Series], window: Window, most: usize, gaps: Option<Duration>) -> Done {\n",
            "fn shown_samples(series: &[Series], window: Window, gaps: Option<Duration>) -> Done {\n",
        ),
        (
            "    let dated = !window.one_day();\n"
            "    let total: usize = series.iter().map(|one| one.samples().len()).sum();\n"
            "    let mut left = most;\n"
            "    for one in series {\n"
            "        if left == 0 {\n"
            "            break;\n"
            "        }\n"
            "        outln!(\"{one}   {} · {}\", window.shown(), counted(one.samples().len() as u64, \"sample\"))?;\n"
            "        let mut last: Option<SystemTime> = None;\n"
            "        for sample in one.samples().iter().take(left) {\n",
            "    let dated = !window.one_day();\n"
            "    for one in series {\n"
            "        outln!(\"{one}   {} · {}\", window.shown(), counted(one.samples().len() as u64, \"sample\"))?;\n"
            "        let mut last: Option<SystemTime> = None;\n"
            "        for sample in one.samples() {\n",
        ),
        (
            "            last = Some(sample.at);\n"
            "        }\n"
            "        left = left.saturating_sub(one.samples().len());\n"
            "    }\n"
            "    if total > most {\n"
            "        let narrow = \"narrow with --where, --from and --to, aggregate with --every, or raise --limit\";\n"
            "        asked::say(\"metrics read\", format!(\"showing {most} of {total} samples: {narrow}\"));\n"
            "    }\n"
            "    Ok(())\n}\n",
            "            last = Some(sample.at);\n"
            "        }\n"
            "    }\n"
            "    Ok(())\n}\n",
        ),
        (
            "/// A sample a line, and a last line with how many more there were.\n"
            "fn json_samples(series: &[Series], most: usize) -> Done {\n"
            "    let total: usize = series.iter().map(|one| one.samples().len()).sum();\n"
            "    let mut left = most;\n"
            "    for one in series {\n"
            "        if left == 0 {\n"
            "            break;\n"
            "        }\n"
            "        for sample in one.samples().iter().take(left) {\n",
            "/// A sample a line, and a last line with the page after it when there is\n"
            "/// one, which `--after` takes.\n"
            "fn json_samples(series: &[Series], next: Option<&str>) -> Done {\n"
            "    for one in series {\n"
            "        for sample in one.samples() {\n",
        ),
        (
            "            outln!(\"{row}\")?;\n"
            "        }\n"
            "        left = left.saturating_sub(one.samples().len());\n"
            "    }\n"
            "    if total > most { outln!(\"{}\", json!({ \"more\": total - most })) } else { Ok(()) }\n}\n",
            "            outln!(\"{row}\")?;\n"
            "        }\n"
            "    }\n"
            "    json_next(next)\n}\n\n"
            "/// The JSON's last line when more is there: `{\"next\": …}`, which `--after` takes.\n"
            "fn json_next(next: Option<&str>) -> Done {\n"
            "    match next {\n"
            "        Some(next) => outln!(\"{}\", json!({ \"next\": next })),\n"
            "        None => Ok(()),\n"
            "    }\n}\n",
        ),
        (
            "    let groups = query.aggregate(op)?.groups;\n"
            "    if asked.has(\"--json\") {\n"
            "        return json_buckets(&groups);\n"
            "    }\n",
            "    let most = asked.count(\"--limit\", SHOWN)?;\n"
            "    let page = paged(query, &asked, most).aggregate(op)?;\n"
            "    let groups = page.groups;\n"
            "    if asked.has(\"--json\") {\n"
            "        json_buckets(&groups)?;\n"
            "        return json_next(page.next.as_deref());\n"
            "    }\n",
        ),
        (
            "    shown_buckets(&groups, window)\n}\n",
            "    shown_buckets(&groups, window)?;\n"
            "    read_on(\"metrics aggregate\", &format!(\"the first {most} buckets\"), page.next.as_deref())\n}\n",
        ),
        (
            "    let mut query = metrics.query().name(name).from(window.from);\n",
            "    let query = metrics.query().name(name);\n"
            "    let mut query = match window.since {\n"
            "        Some(span) => query.since(span),\n"
            "        None => query.from(window.from),\n"
            "    };\n",
        ),
    ],
)

edit(
    "crates/cli/src/help.rs",
    [
        (
            "        flag(\"--limit\", \"<count>\", \"how many samples to print at most; 1000 by default\"),\n"
            "        flag(\"--json\", \"\", \"one JSON object a sample, the time in UTC\"),\n",
            "        flag(\"--limit\", \"<count>\", \"how many samples a page holds; 1000 by default, 100000 at most\"),\n"
            "        flag(\"--after\", \"<next>\", \"the page after this one, as the end of the last one says\"),\n"
            "        flag(\"--json\", \"\", \"one JSON object a sample, the time in UTC, and the next page's last\"),\n",
        ),
        (
            "        flag(\"--json\", \"\", \"one JSON object a bucket, the time in UTC\"),\n",
            "        flag(\"--limit\", \"<count>\", \"how many buckets a page holds; 1000 by default, 100000 at most\"),\n"
            "        flag(\"--after\", \"<next>\", \"the page after this one, as the end of the last one says\"),\n"
            "        flag(\"--json\", \"\", \"one JSON object a bucket, the time in UTC, and the next page's last\"),\n",
        ),
    ],
)
