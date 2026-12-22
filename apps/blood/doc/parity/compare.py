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
    (work / "workspace.blood").write_text(
        'Workspace { members: ["doc", "pkg/md", "main"], default: ["main"] }\n'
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
        totals = {RUST: [], PORT: []}
        counts = set()
        for i in range(8):
            for exe in ([RUST, PORT] if i % 2 else [PORT, RUST]):
                ns, rows = map(int, subprocess.check_output([exe, "bench", path]).split())
                counts.add(rows)
                if i:
                    totals[exe].append(ns / 1_000_000)
        assert len(counts) == 1, counts
        print(size, counts.pop(), "rows", *(f"{exe.name} {statistics.median(values):.2f} ms" for exe, values in totals.items()))


if __name__ == "__main__":
    if "--reuse" not in sys.argv:
        build()
    failed = 0 if "--bench-only" in sys.argv else compare()
    if "--no-bench" not in sys.argv:
        parse_big_file()
    sys.exit(bool(failed))
