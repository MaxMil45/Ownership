// Builds the documentation site: plain HTML from the Markdown in this
// repository, plus the app's glossary. No dependencies.
//
//   node scripts/docs-site/build.mjs            # writes target/site/
//   node scripts/docs-site/build.mjs --out dir  # somewhere else
//
// A link to a missing page or file stops the build; a link to a missing
// heading on a page is reported as a warning.

import { readFileSync, writeFileSync, mkdirSync, rmSync, readdirSync, existsSync, statSync } from "node:fs";
import { dirname, join, relative, resolve, posix } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { render, escapeHtml, slug } from "./markdown.mjs";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..", "..");
const REPO_URL = "https://github.com/MaxMil45/Ownership";
const SITE_TITLE = "Ownership Engine";

const md = (dir) =>
  readdirSync(join(ROOT, dir))
    .filter((f) => f.endsWith(".md"))
    .sort()
    .map((f) => `${dir}/${f}`);

/** Every Markdown page: repository path -> site path, and its section. */
function pages() {
  const list = [
    { src: "docs/guide/index.md", out: "index.html", section: "Start" },
    { src: "docs/guide/install.md", out: "install.html", section: "Start" },
    { src: "docs/guide/first-run.md", out: "first-run.html", section: "Start" },
    { src: "docs/guide/daily-use.md", out: "daily-use.html", section: "Start" },
    { src: "docs/guide/lab.md", out: "lab.html", section: "Start" },
    { src: "extension/README.md", out: "extension.html", section: "Using it", nav: "The browser extension" },
    { src: "docs/how-to-run.md", out: "reference.html", section: "Using it", nav: "Command reference" },
    { src: "docs/api-v1.md", out: "api.html", section: "Using it", nav: "Local API (/v1)" },
    { src: "docs/corrections-guide.md", out: "corrections.html", section: "Using it", nav: "Correcting the registry" },
  ];
  for (const f of md("docs/field-guide")) list.push({ src: f, out: `field-guide/${posix.basename(f, ".md")}.html`, section: "field-guide" });
  for (const f of md("events/specs")) list.push({ src: f, out: `rules/${posix.basename(f, ".md")}.html`, section: "rules" });
  for (const f of md("docs/adr")) list.push({ src: f, out: `adr/${posix.basename(f, ".md")}.html`, section: "adr" });
  list.push({ src: "studies/README.md", out: "studies/index.html", section: "Background", nav: "Evidence studies" });
  for (const f of md("studies").filter((f) => !f.endsWith("README.md")))
    list.push({ src: f, out: `studies/${posix.basename(f, ".md")}.html`, section: "studies" });
  for (const f of md("studies/specs")) list.push({ src: f, out: `studies/specs/${posix.basename(f, ".md")}.html`, section: "studies" });
  list.push(
    { src: "docs/security-review.md", out: "security.html", section: "Project", nav: "Security review" },
    { src: "docs/accessibility-check.md", out: "accessibility.html", section: "Project", nav: "Screen-reader check" },
    { src: "ROADMAP.md", out: "roadmap.html", section: "Project", nav: "Roadmap" },
    { src: "CHANGELOG.md", out: "changelog.html", section: "Project", nav: "Changelog" },
    { src: "docs/release-checklist.md", out: "release-checklist.html", section: "Project", nav: "Release checklist" },
  );
  return list;
}

/** Relative link from one site page to another. */
function hrefFrom(fromOut, toOut) {
  const r = posix.relative(posix.dirname(fromOut), toOut);
  return r === "" ? posix.basename(toOut) : r;
}

function nav(current, groups) {
  let out = "";
  for (const g of groups) {
    out += `<h2>${escapeHtml(g.title)}</h2>\n<ul>\n`;
    for (const item of g.items) {
      const here = item.out === current ? ' aria-current="page"' : "";
      out += `<li><a href="${escapeHtml(hrefFrom(current, item.out))}"${here}>${escapeHtml(item.label)}</a></li>\n`;
    }
    out += "</ul>\n";
  }
  return out;
}

function layout({ out, title, body, groups, source }) {
  const css = hrefFrom(out, "site.css");
  const edit = source ? `<p class="source">Source: <a href="${REPO_URL}/blob/main/${escapeHtml(source)}" rel="noopener">${escapeHtml(source)}</a></p>\n` : "";
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${escapeHtml(title)} · ${SITE_TITLE}</title>
<link rel="stylesheet" href="${escapeHtml(css)}">
</head>
<body>
<a class="skip" href="#main">Skip to the text</a>
<header><a href="${escapeHtml(hrefFrom(out, "index.html"))}">${SITE_TITLE}</a> <span>documentation</span></header>
<div class="wrap">
<nav aria-label="Pages">
${nav(out, groups)}</nav>
<main id="main">
${body}${edit}</main>
</div>
</body>
</html>
`;
}

function listPage(title, intro, items, from) {
  let body = `<h1>${escapeHtml(title)}</h1>\n<p>${intro}</p>\n<ul class="index">\n`;
  for (const it of items) body += `<li><a href="${escapeHtml(hrefFrom(from, it.out))}">${escapeHtml(it.title)}</a></li>\n`;
  return body + "</ul>\n";
}

async function glossaryPage() {
  const g = await import(pathToFileURL(join(ROOT, "web/src/glossary.ts")).href);
  let body = "<h1>Glossary</h1>\n<p>The words the app and these pages use, in plain language. The same notes appear in the app when you hover a dotted-underlined word, and on its Guide page.</p>\n";
  const ids = new Set();
  for (const group of g.GROUPS) {
    const entries = g.GLOSSARY.filter((e) => e.group === group.id);
    if (!entries.length) continue;
    const gid = slug(group.title);
    ids.add(gid);
    body += `<h2 id="${gid}">${escapeHtml(group.title)}</h2>\n<dl>\n`;
    for (const e of entries) {
      ids.add(e.id);
      body += `<dt id="${escapeHtml(e.id)}">${escapeHtml(e.term)}</dt>\n<dd>${escapeHtml(e.long)}</dd>\n`;
    }
    body += "</dl>\n";
  }
  return { body, count: g.GLOSSARY.length, ids };
}

export async function build(outDir) {
  const list = pages();
  const bySrc = new Map(list.map((p) => [p.src, p]));
  // Folders and the glossary's source have generated pages of their own.
  for (const [src, out] of [
    ["web/src/glossary.ts", "glossary.html"],
    ["docs/field-guide", "field-guide/index.html"],
    ["events/specs", "rules/index.html"],
    ["docs/adr", "adr/index.html"],
    ["studies", "studies/index.html"],
  ])
    bySrc.set(src, { out });
  const errors = [];
  const warnings = [];
  const anchors = new Map(); // site path -> Set of ids
  const pendingAnchors = []; // [from, toOut, id]
  const rendered = [];

  for (const p of list) {
    const path = join(ROOT, p.src);
    if (!existsSync(path)) {
      errors.push(`missing page source ${p.src}`);
      continue;
    }
    const resolveLink = (target) => {
      if (/^(https?:|mailto:)/.test(target)) return target;
      const [file, hash] = target.split("#");
      if (file === "") {
        pendingAnchors.push([p.out, p.out, hash, p.src]);
        return target;
      }
      let decodedFile;
      try {
        decodedFile = decodeURI(file);
      } catch {
        errors.push(`${p.src}: malformed percent-encoding in link ${target}`);
        return null;
      }
      const repoPath = posix.normalize(posix.join(posix.dirname(p.src), decodedFile)).replace(/\/$/, "");
      const page = bySrc.get(repoPath);
      if (page) {
        if (hash) pendingAnchors.push([p.out, page.out, hash, p.src]);
        return hrefFrom(p.out, page.out) + (hash ? `#${hash}` : "");
      }
      const abs = join(ROOT, repoPath);
      if (repoPath.startsWith("..") || !existsSync(abs)) {
        errors.push(`${p.src}: link to ${target} (no such file in the repository)`);
        return null;
      }
      const kind = statSync(abs).isDirectory() ? "tree" : "blob";
      return `${REPO_URL}/${kind}/main/${repoPath}${hash ? `#${hash}` : ""}`;
    };
    const r = render(readFileSync(path, "utf8"), { resolveLink });
    anchors.set(p.out, new Set(r.headings.map((h) => h.id)));
    rendered.push({ ...p, title: r.title ?? posix.basename(p.src, ".md"), html: r.html });
  }

  const glossary = await glossaryPage();
  anchors.set("glossary.html", glossary.ids);

  const section = (name) => rendered.filter((p) => p.section === name);
  const studyMethods = section("studies").filter((p) => !p.out.startsWith("studies/specs/"));
  const studySpecs = section("studies").filter((p) => p.out.startsWith("studies/specs/"));
  const groups = [
    { title: "Start", items: section("Start").map((p) => ({ out: p.out, label: p.nav ?? p.title })) },
    {
      title: "Using it",
      items: [
        ...section("Using it").map((p) => ({ out: p.out, label: p.nav ?? p.title })),
        { out: "glossary.html", label: "Glossary" },
      ],
    },
    {
      title: "Background",
      items: [
        { out: "field-guide/index.html", label: "Field guide to the forms" },
        { out: "rules/index.html", label: "Event rules" },
        { out: "adr/index.html", label: "Decisions (ADRs)" },
        ...section("Background").map((p) => ({ out: p.out, label: p.nav ?? p.title })),
      ],
    },
    { title: "Project", items: section("Project").map((p) => ({ out: p.out, label: p.nav ?? p.title })) },
  ];

  const extra = [
    {
      out: "field-guide/index.html",
      title: "Field guide to the forms",
      body: listPage("Field guide to the forms", "What each SEC form says, who files it, when, and what the engine reads from it.", section("field-guide"), "field-guide/index.html"),
    },
    {
      out: "rules/index.html",
      title: "Event rules",
      body: listPage(
        "Event rules",
        "Every event is found by a versioned rule (<code>insider.cluster_buy@1</code>). A changed rule is a new version; each version's specification stays here.",
        section("rules"),
        "rules/index.html",
      ),
    },
    {
      out: "adr/index.html",
      title: "Decisions (ADRs)",
      body: listPage("Decisions (ADRs)", "Architecture decision records: what was decided, why, and what it costs. Later changes are addenda at the end of each.", section("adr"), "adr/index.html"),
    },
    { out: "glossary.html", title: "Glossary", body: glossary.body },
  ];

  // The studies index is studies/README.md; list the methods and specs under it.
  const studiesIndex = rendered.find((p) => p.out === "studies/index.html");
  if (studiesIndex) {
    const li = (items) => items.map((it) => `<li><a href="${escapeHtml(hrefFrom("studies/index.html", it.out))}">${escapeHtml(it.title)}</a></li>`).join("\n");
    studiesIndex.html += `<h2 id="methods">Methods</h2>\n<ul class="index">\n${li(studyMethods)}\n</ul>\n<h2 id="specifications">Specifications (committed before each run)</h2>\n<ul class="index">\n${li(studySpecs)}\n</ul>\n`;
    anchors.get("studies/index.html")?.add("methods").add("specifications");
  }

  for (const [from, to, id, src] of pendingAnchors) {
    const ids = anchors.get(to);
    if (ids && ids.size && !ids.has(id)) warnings.push(`${src}: no heading #${id} on ${to}`);
  }
  if (errors.length) return { errors, warnings, pages: 0 };

  const resolvedOut = resolve(outDir);
  if (resolvedOut === ROOT || resolvedOut === dirname(ROOT) || resolvedOut === "/" || /^[A-Za-z]:\\?$/.test(resolvedOut)) {
    throw new Error(`refusing to remove unsafe output directory: ${resolvedOut}`);
  }
  rmSync(resolvedOut, { recursive: true, force: true });
  const write = (out, html) => {
    const f = join(outDir, out);
    mkdirSync(dirname(f), { recursive: true });
    writeFileSync(f, html);
  };
  for (const p of rendered) write(p.out, layout({ out: p.out, title: p.title, body: p.html, groups, source: p.src }));
  for (const p of extra) write(p.out, layout({ out: p.out, title: p.title, body: p.body, groups }));
  write("site.css", readFileSync(join(ROOT, "scripts/docs-site/site.css"), "utf8"));
  writeFileSync(join(outDir, ".nojekyll"), "");
  return { errors, warnings, pages: rendered.length + extra.length, glossary: glossary.count };
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const i = process.argv.indexOf("--out");
  if (i > 0 && !process.argv[i + 1]) {
    console.error("error: --out requires a directory path");
    process.exit(2);
  }
  const outDir = resolve(i > 0 ? process.argv[i + 1] : join(ROOT, "target", "site"));
  const t = Date.now();
  const r = await build(outDir);
  for (const w of r.warnings) console.warn(`warning: ${w}`);
  for (const e of r.errors) console.error(`error: ${e}`);
  if (r.errors.length) {
    console.error(`${r.errors.length} broken link(s) or missing page(s); nothing written`);
    process.exit(1);
  }
  console.log(`${r.pages} pages (${r.glossary} glossary terms) in ${relative(process.cwd(), outDir) || "."} in ${Date.now() - t} ms; ${r.warnings.length} warning(s)`);
}
