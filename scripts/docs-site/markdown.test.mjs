// Run with: node --test scripts/docs-site/markdown.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { render, slug } from "./markdown.mjs";

const html = (md, opts) => render(md, opts).html;

test("headings get GitHub-style ids, unique on the page", () => {
  const r = render("# Then vs. now\n\n## 3b. Alerts\n\n## 3b. Alerts\n");
  assert.equal(r.title, "Then vs. now");
  assert.deepEqual(
    r.headings.map((h) => h.id),
    ["then-vs-now", "3b-alerts", "3b-alerts-1"],
  );
  assert.equal(slug("The local API (`oe serve`)"), "the-local-api-oe-serve");
});

test("raw HTML is escaped, never passed through", () => {
  assert.equal(html("a <script>x</script> & b"), "<p>a &lt;script&gt;x&lt;/script&gt; &amp; b</p>\n");
  assert.match(html("```\n<b>\n```"), /<pre><code>&lt;b&gt;<\/code><\/pre>/);
});

test("inline code, bold, italic and links", () => {
  assert.equal(
    html("Run `oe *serve*` **now**, *then* see [the guide](how-to-run.md#4-the-database)."),
    '<p>Run <code>oe *serve*</code> <strong>now</strong>, <em>then</em> see <a href="how-to-run.md#4-the-database">the guide</a>.</p>\n',
  );
  assert.equal(html("snake_case_name stays"), "<p>snake_case_name stays</p>\n");
  assert.match(html("see <https://www.sec.gov/>"), /<a href="https:\/\/www.sec.gov\/" rel="noopener">/);
  assert.match(html("bare https://rustup.rs."), /<a href="https:\/\/rustup.rs" rel="noopener">https:\/\/rustup.rs<\/a>\.<\/p>/);
});

test("links go through the resolver", () => {
  const out = html("[a](x.md) [b](y.md)", { resolveLink: (t) => (t === "x.md" ? "x.html" : null) });
  assert.equal(out, '<p><a href="x.html">a</a> b</p>\n');
});

test("tight and loose lists, nested lists and code inside items", () => {
  assert.equal(html("- one\n- two\n"), "<ul>\n<li>one</li>\n<li>two</li>\n</ul>\n");
  assert.equal(html("1. one\n\n2. two\n"), "<ol>\n<li><p>one</p></li>\n<li><p>two</p></li>\n</ol>\n");
  const nested = html("- a\n  - b\n- c\n");
  assert.equal(nested, "<ul>\n<li>a\n<ul>\n<li>b</li>\n</ul></li>\n<li>c</li>\n</ul>\n");
  const code = html("1. **Build**:\n\n   ```powershell\n   cargo build\n   ```\n\n2. Next\n");
  assert.match(code, /<li><p><strong>Build<\/strong>:<\/p>\n<pre><code class="language-powershell">cargo build<\/code><\/pre><\/li>/);
  assert.match(code, /<li><p>Next<\/p><\/li>/);
  assert.equal(html("3. three\n4. four\n"), '<ol start="3">\n<li>three</li>\n<li>four</li>\n</ol>\n');
});

test("tables with escaped pipes and code cells", () => {
  const out = html("| What | How |\n| --- | ---: |\n| a \\| b | `x|y` |\n");
  assert.match(out, /<th>What<\/th><th style="text-align:right">How<\/th>/);
  assert.match(out, /<td>a \| b<\/td><td style="text-align:right"><code>x\|y<\/code><\/td>/);
});

test("quotes, rules and paragraphs that end at a block", () => {
  assert.equal(html("> quoted\n> more\n"), "<blockquote>\n<p>quoted\nmore</p>\n</blockquote>\n");
  assert.equal(html("text\n\n---\n"), "<p>text</p>\n<hr>\n");
  assert.equal(html("text\n- item\n"), "<p>text</p>\n<ul>\n<li>item</li>\n</ul>\n");
});
