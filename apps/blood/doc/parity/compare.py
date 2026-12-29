"""Build both parsers in scratch space, compare full documents and time parsing."""

import ast
import collections
import html as html_lib
import itertools
import json
from pathlib import Path
import random
import re
import shutil
import statistics
import subprocess
import sys


HERE = Path(__file__).resolve().parent
BLOOD = HERE.parents[1]
REPO = BLOOD.parents[1]
SCRATCH = Path.home() / ".cache/mdow-blood-parity/scratch/doc"
RUST = SCRATCH / "target/release/ref-doc"
PORT = SCRATCH / "dump"


def build():
    src = SCRATCH / "src"
    src.mkdir(parents=True, exist_ok=True)
    for name, original in [
        ("main.rs", HERE / "main.rs.in"),
        ("doc.rs", REPO / "apps/rune/src/doc.rs"),
        ("html.rs", REPO / "apps/rune/src/doc/html.rs"),
    ]:
        link = src / name
        if link.is_symlink():
            link.unlink()
        link.symlink_to(original)
    (SCRATCH / "Cargo.toml").write_text(
        '[package]\nname="ref-doc"\nversion="0.1.0"\nedition="2024"\n'
        '[dependencies]\ncomrak={version="=1.3.0",default-features=false}\nhtmd="=0.7.0"\n'
    )
    subprocess.run(["cargo", "build", "--release", "--offline", "-j2"], cwd=SCRATCH, check=True)
    work = SCRATCH / "blood"
    (work / "main").mkdir(parents=True, exist_ok=True)
    for folder in ["doc", "pkg/md"]:
        target = work / folder
        if target.exists():
            shutil.rmtree(target)
        shutil.copytree(BLOOD / folder, target)
    toolchain = re.search(r'toolchain: "[^"]+"', (BLOOD / "workspace.blood").read_text()).group()
    (work / "workspace.blood").write_text(
        'Workspace { members: ["doc", "pkg/md", "main"], default: ["main"], ' + toolchain + " }\n"
    )
    (work / "main/package.blood").write_text(
        'Package { name: "dump", entry: "dump.main", deps: [Dep { name: "doc" }] }\n'
    )
    shutil.copyfile(HERE / "main.blood.in", work / "main/main.blood")
    subprocess.run(["blood", "pkg", "lock", "--offline"], cwd=work, check=True)
    subprocess.run(["blood", "build", "dump.main", "-o", PORT], cwd=work, check=True)


def samples():
    for path in sorted(REPO.rglob("*.md")):
        if any(p in path.parts for p in (".blood", ".git", "node_modules", "target")):
            continue
        group = "parity" if BLOOD / "parity/docs" in path.parents else "repo"
        yield group, str(path.relative_to(REPO)), path.read_bytes(), "md"

    # Run the local parser examples too, including GFM extensions and malformed inputs.
    seen = set()
    for path in sorted((BLOOD / "pkg/md").glob("*_tests.blood")):
        for m in re.finditer(r'\b(?:common|github|to_html|to_html_with)\(("(?:[^"\\]|\\.)*")', path.read_text()):
            literal = m.group(1)
            if re.search(r"\$[a-zA-Z_{]", literal) or literal in seen:
                continue
            seen.add(literal)
            try:
                text = ast.literal_eval(literal).replace("$$", "$").encode()
            except SyntaxError:
                continue
            yield "md-examples", f"{path.name}:{m.start()}", text, "md"

    for path in sorted(SCRATCH.glob("*spec.json")):
        for case in json.loads(path.read_text()):
            yield path.stem, case["example"], case["markdown"].encode(), "md"

    gfm = SCRATCH / "gfm.html"
    if gfm.exists():
        examples = re.findall(r'id="example-(\d+)">.*?<code class="language-markdown">(.*?)</code>', gfm.read_text(), re.S)
        for number, body in examples:
            text = html_lib.unescape(re.sub(r"</?span[^>]*>", "", body)).replace("→", "\t")
            yield "gfm-spec", number, text.encode(), "md"

    rng = random.Random(424242)
    atoms = [
        "reader", "a &amp; b", "café £", "中文", "🎨", "a\\*b", "`a + b`",
        "**bold**", "_light_", "*a **b** c*", "~~cut~~", "~s~", "a&nbsp;b",
        "[here](../folder/file.md#x)", "<x@example.org>", "https://example.org/foo",
        "www.example.org", "mail@example.org", "[ref][r]", "![a](p%20b.png)",
        "![logo](https://example.org/a.png)", "[![badge](b.svg)](https://example.org)",
        "$x_{j}+y$", "$$a*b$$", "a  \nb", "a\nb", "a\\\nb", "<b>B</b>", "<kbd>key</kbd>",
        "<sub>i</sub><sup>2</sup>", "<u>yes</u>", "<mark>word</mark>", "a<br>b",
        '<a href="u">**bold**</a>', '<img src="p.png" alt="logo">', "a[^a]", "b[^b]",
    ]
    for i in range(3200):
        def phrase():
            return " ".join(rng.choices(atoms, k=rng.randint(1, 5)))

        parts = []
        if rng.randrange(3) == 0:
            parts.append('---\ntitle: "My title"\n---')
        for _ in range(rng.randint(2, 10)):
            a, b = phrase(), phrase()
            parts.append(rng.choice([
                a, b, f"{'#' * rng.randint(1, 6)} {a}", f"{a}\n===", f"> {a}\n> {b}",
                f"> [!{rng.choice(['NOTE','TIP','CAUTION','WARNING','IMPORTANT'])}]{rng.choice(['',' Title',' •'])}\n> {a}",
                f"- [x] {a}\n- [ ] {b}", f"3. {a}\n4. {b}", f"- {a}\n  - {b}",
                f"Term\n: {a}\n: {b}", f"```{rng.choice(['', 'math', 'mermaid', 'Rust', 'js{1,2}'])}\n{a}\n{b}\n```",
                "    code\n    next", "***", "$$\nx^2 + y^2\n$$", "| a | b |\n|:-|-:|\n| one | **two** |",
                "<p><img src='a.png' alt='A'></p>", f"<details open><summary>More</summary>\n\n{a}\n\n</details>",
                "<details><summary><b>Show</b></summary>Inside</details>",
                "[![test](a.png)](url) ![](missing.png)", "# Same\n\n## Same",
            ]))
        parts += ["[r]: /docs", "[^b]: Second", "[^a]: First **note**"]
        yield "generated", i, "\n\n".join(parts).encode(), "md"
    # Bare addresses, whole and broken by entities, escapes and marks.
    bits = [
        "me", "a_b", "a.b", "a-b", "+", "@", "@", "&#64;", "&commat;", "\\@", "\\.", "&#46;", ".", "_", "*", "~~", "**",
        "url.test", "x.org", "www.", "https://", "mailto:", "xmpp:", "/", "/@me", ":", ",", "(", ")", "<", ">", "&amp;",
        " ", " ", "`c@d.e`", "[a@b.co](u)", "[", "]", "é", "1", "\n", "!", "?", "|",
    ]
    for i in range(20000):
        yield "addresses", i, "".join(rng.choices(bits, k=rng.randint(2, 9))).encode(), "md"
    for i in range(300):
        items = rng.choices([
            "<h1>Top</h1>", "<p>Text with <em>a</em> and <strong>b</strong>.</p>",
            "<p>One<br>two</p>", "<p><a href='/a'>go</a> now</p>", "<p><img src='a.png'></p>",
            "<ul><li>one</li><li>two</li></ul>", "<blockquote>Text</blockquote>",
            "<pre><code class='language-rust'>a &lt; b</code></pre>", "<script>hidden()</script>",
            "<table><tr><th>Title</th></tr><tr><td>A</td></tr></table>", "<div>Test</div>",
        ], k=6)
        html = "<html><head><title>Test &amp; page</title></head><body>" + "".join(items) + "</body></html>"
        yield "generated-html", i, html.encode(), "html"
    for n in [59, 60, 61, 119, 120, 121, 200]:
        text = "# Top\n\n```python\n" + "π = 1\n" * n + "```\n\n" + "1. item\n" * n + "\n# Top"
        yield "chunks", n, text.encode(), "md"
    yield "chunks", "long-info", b"```" + b"a" * 500 + b"\n" + b"x\n" * 200 + b"```", "md"
    for i, text in enumerate([
        "a\n: b\n\n: c", "a\n: b\n\n  more", "a\n: b\n  - nested\n  - list",
        "Term\n:  one\n:   two", "a\n: b\n\n    more\n    next", "x\n: y\n\n    # head",
        "a\n\n: b\n\nc\n\n: d", "a\n: b\nc\n: d", "a\n: b\n\n  > quote",
        "a\n:", "a\n:\n  b", "a\n:     b", "a\n: # hi", "a\n: [x] text",
        "a\n: b\n\n```\ncode\n```", "a\n: term\n  : def", "a\n: - one\n  - two",
        "x [^a]\n\n[^a]: [^a]", "a[^x] b[^y]\n\n[^x]: one\n[^y]: two [^x]",
        "a[^x] b[^x]\n\n[^x]: one\n\n[^x]: two", "a[^x]\n\n[^x]: first\nnext",
        "a[^x]\n\n[^x]: one\n    indented\n\n    next",
        "[^a] [^b]\n\n[^a]: a[^b]\n[^b]: b[^c]\n[^c]: c",
        "> [!NOTE] title &amp; foo\n> hi", "> [!tip]hello\n> t",
        "<details open><summary>Hi</summary>inside</details>",
        "> " * 5000 + "deep", "<details>\n" * 300 + "deep\n",
        "- [ ]\n- [X]", "a\n---\n\nb\n:---\nx", "foo \0 hi",
        "[a] " * 30 + "\n\n[a]: /" + "a" * 6000,
        "> [!note] yes\n> a\n> ---", "> [!NOTE]\n> a\n> ===",
        "[^ab cd]\n\n[^ab cd]: text", "x [^a]\n\n> [^a]: note",
        "a [^1]\n\n[^1]: foo [r]\n\n[r]: /url",
        "[^a]\n\n[^a]: one\n    [^b]: two\n\nagain [^b]",
        "![a](#foo)", "![A](a.png)\n: b", "Name\n~ description",
        "x [^a]\n\n- [^a]: note", "x [^a]\n\n[^a]:x",
        "a [^x]\n\n[^x]: # hi", "intro\n[^a]: note\n\nend [^a]",
        "[^x]: hello\n\n[^x]", "[^x]\n\n[^x]:\n\nAfter",
        "a\n: b\n  [^f]: note\n\n[^f]", "a [^one]\n\n[^one]: hello\n\n  next",
        "x [^a]\n\n[^a]:\n        pre", "[^a]\n\n[^a]: x\n\n    ```js\n    x\n    ```",
        "> # [!NOTE] heading\n> text", "> [!note]\n> ---", "> [!note]\nplain",
        "> [!note]\n> a | b\n> ---|---\n> x|y", "> > [!note] nested\n> > hi",
        "a [^a] [^**hi**]\n\n[^a]: test", "A [^a] [^b c]\n\n[^a]: test\n\n[^b c]: url",
        "a[^x] [^n](url)\n\n[^x]: one", "a [^x](url)\n\n[^x]: note",
    ]):
        yield "extensions", i, text.encode(), "md"
    for i, text in enumerate([
        "<details open><summary>Hi</summary>inside</details>",
        "<ul><li>a<ul><li>b</li></ul></li></ul>", "<pre>abc\nxyz</pre>",
        '<ol start="4"><li>one</li><li>two</li></ol>',
        "<p>hello <del>gone</del> <u>go</u> <mark>a</mark></p>",
        "<h1>Top</h1>" + "<div><blockquote>" * 2000 + "<p>inside</p><script>hidden()</script>" + "</blockquote></div>" * 2000,
        "<ol><li>one<li>two</ol>", "<ul><li><p>a</p></li><li><p>b</p></li></ul>",
        "<title>\u2002Name\u2002</title><p>abc</p>", "<p><code>x`y</code> end</p>",
        "<p><b>One</b><b>Two</b></p>",
        "<p><b>One</b><strong>Two</strong></p>", "<em>1</em><i>2</i>",
        "<pre><code>abc\n```\nfoo</code></pre>",
    ]):
        yield "html", i, text.encode(), "html"


def first_diff(a, b):
    if isinstance(a, list) and isinstance(b, list):
        for x, y in itertools.zip_longest(a, b, fillvalue="<absent>"):
            if x != y:
                return first_diff(x, y)
    return a, b


def compare():
    counts = collections.Counter()
    failures = collections.Counter()
    cases = iter(samples())
    with (SCRATCH / "differences.jsonl").open("w") as out:
        while batch := list(itertools.islice(cases, 100)):
            files = []
            for i, (_, _, data, suffix) in enumerate(batch):
                path = SCRATCH / f"input{i}.{suffix}"
                path.write_bytes(data)
                files.append(path)
            def run(exe):
                result = subprocess.check_output([exe, "dump", *files], timeout=45)
                return [json.loads(row) for row in result.split(b"\n") if row]
            for case, rust, port in zip(batch, run(RUST), run(PORT), strict=True):
                group, name, text, _ = case
                counts[group] += 1
                if rust != port:
                    failures[group] += 1
                    diff = first_diff(rust, port)
                    if failures[group] <= 4:
                        print(group, name, str(diff)[:200])
                    print(json.dumps([group, name, text.decode(), diff, rust, port]), file=out)
    for group, n in counts.items():
        print(f"{group}: {n-failures[group]}/{n}")
    return failures.total()


def parse_big_file():
    section = (BLOOD / "parity/docs/features.md").read_bytes()
    section = section[section.index(b"# Features"):] + b"\n\n"
    for size in [1_000_000, 5_000_000]:
        path = SCRATCH / "bench.md"
        data = (section * (size // len(section) + 1))[:size]
        path.write_bytes(data.decode(errors="ignore").encode().ljust(size))
        expected, actual = [subprocess.check_output([exe, "dump", path], timeout=45) for exe in (RUST, PORT)]
        assert expected == actual or json.loads(expected) == json.loads(actual), size
        totals = {RUST: [], PORT: []}
        counts = set()
        for i in range(8):
            for exe in ([RUST, PORT] if i % 2 else [PORT, RUST]):
                ns, rows = map(int, subprocess.check_output([exe, "bench", path], timeout=45).split())
                counts.add(rows)
                if i:
                    totals[exe].append(ns / 1_000_000)
        assert len(counts) == 1, counts
        print(size, counts.pop(), "rows", *(
            f"{exe.name} {statistics.median(values):.2f} ms ({min(values):.2f}–{max(values):.2f})"
            for exe, values in totals.items()
        ))


if __name__ == "__main__":
    if "--reuse" not in sys.argv:
        build()
    failed = 0 if "--bench-only" in sys.argv else compare()
    if "--no-bench" not in sys.argv:
        parse_big_file()
    sys.exit(bool(failed))
