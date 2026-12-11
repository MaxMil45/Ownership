// A small Markdown renderer for the documentation site: only what the files in
// this repository use (headings, paragraphs, lists, fenced code, tables, quotes,
// rules; code, bold, italic, links and autolinks inline). Raw HTML is escaped,
// never passed through. No dependencies.

export function escapeHtml(s) {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}

/** GitHub-style heading id: lower case, punctuation dropped, spaces to dashes. */
export function slug(text) {
  return text
    .toLowerCase()
    .replace(/<[^>]*>/g, "")
    .replace(/[^\p{L}\p{N}\s_-]/gu, "")
    .trim()
    .replace(/\s/g, "-");
}

/** Plain text of inline Markdown (for titles and ids). */
export function plainText(s) {
  return s
    .replace(/`([^`]*)`/g, "$1")
    .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/(\*\*|__)(.+?)\1/g, "$2")
    .replace(/(\*|_)(.+?)\1/g, "$2");
}

// ---- inline ---------------------------------------------------------------

function inline(src, ctx) {
  let out = "";
  let i = 0;
  while (i < src.length) {
    const rest = src.slice(i);
    let m;
    if (rest[0] === "\\" && /^\\[\\`*_[\]()#+\-.!|<>]/.test(rest)) {
      out += escapeHtml(rest[1]);
      i += 2;
    } else if ((m = /^(`+)([\s\S]*?[^`])\1(?!`)/.exec(rest))) {
      out += `<code>${escapeHtml(m[2].trim() === "" ? m[2] : m[2].replace(/^ (.*) $/, "$1"))}</code>`;
      i += m[0].length;
    } else if ((m = /^<(https?:\/\/[^\s<>]+)>/.exec(rest))) {
      out += link(m[1], escapeHtml(m[1]), ctx);
      i += m[0].length;
    } else if ((m = /^!?\[((?:[^\]\\]|\\.)*)\]\(([^()\s]*(?:\([^()\s]*\)[^()\s]*)*)(?:\s+"[^"]*")?\)/.exec(rest))) {
      out += link(m[2], inline(m[1], ctx), ctx);
      i += m[0].length;
    } else if ((m = /^(\*\*|__)(?=\S)([\s\S]*?\S)\1/.exec(rest))) {
      out += `<strong>${inline(m[2], ctx)}</strong>`;
      i += m[0].length;
    } else if ((m = /^\*(?=[^\s*])([\s\S]*?[^\s*])\*(?!\*)/.exec(rest))) {
      out += `<em>${inline(m[1], ctx)}</em>`;
      i += m[0].length;
    } else if ((m = /^_(?=\S)([\s\S]*?\S)_(?![\p{L}\p{N}])/u.exec(rest)) && !/[\p{L}\p{N}]$/u.test(src.slice(0, i))) {
      out += `<em>${inline(m[1], ctx)}</em>`;
      i += m[0].length;
    } else if ((m = /^https?:\/\/[^\s<>()]*[^\s<>().,;:!?'"*_]/.exec(rest)) && !/[\p{L}\p{N}/]$/u.test(src.slice(0, i))) {
      out += link(m[0], escapeHtml(m[0]), ctx);
      i += m[0].length;
    } else {
      out += escapeHtml(rest[0]);
      i += 1;
    }
  }
  return out;
}

function link(target, label, ctx) {
  const href = ctx.resolveLink ? ctx.resolveLink(target) : target;
  if (href === null) return label; // the resolver dropped it
  const external = /^https?:\/\//.test(href);
  return `<a href="${escapeHtml(href)}"${external ? ' rel="noopener"' : ""}>${label}</a>`;
}

// ---- blocks ---------------------------------------------------------------

const FENCE = /^(\s*)(`{3,}|~{3,})\s*([\w+-]*)\s*$/;
const HEADING = /^(#{1,6})\s+(.*?)\s*#*\s*$/;
const BULLET = /^(\s*)([-*+])\s+(.*)$/;
const ORDERED = /^(\s*)(\d{1,9})[.)]\s+(.*)$/;
const RULE = /^\s{0,3}([-*_])(\s*\1){2,}\s*$/;
const TABLE_SEP = /^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)*\|?\s*$/;

function indentOf(line) {
  return line.match(/^\s*/)[0].replace(/\t/g, "    ").length;
}

function dedent(lines, n) {
  return lines.map((l) => {
    let cut = 0;
    let width = 0;
    while (cut < l.length && width < n && (l[cut] === " " || l[cut] === "\t")) {
      width += l[cut] === "\t" ? 4 : 1;
      cut += 1;
    }
    return l.slice(cut);
  });
}

function splitRow(line) {
  let s = line.trim();
  if (s.startsWith("|")) s = s.slice(1);
  if (s.endsWith("|") && !s.endsWith("\\|")) s = s.slice(0, -1);
  const cells = [];
  let cur = "";
  let inCode = false;
  for (let i = 0; i < s.length; i++) {
    const c = s[i];
    if (c === "\\" && s[i + 1] === "|") {
      cur += "|";
      i += 1;
    } else if (c === "`") {
      inCode = !inCode;
      cur += c;
    } else if (c === "|" && !inCode) {
      cells.push(cur.trim());
      cur = "";
    } else cur += c;
  }
  cells.push(cur.trim());
  return cells;
}

function startsBlock(line) {
  return (
    HEADING.test(line) || FENCE.test(line) || BULLET.test(line) || ORDERED.test(line) || /^\s*>/.test(line) || RULE.test(line)
  );
}

function blocks(lines, ctx) {
  let out = "";
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    let m;
    if (line.trim() === "") {
      i += 1;
    } else if ((m = FENCE.exec(line))) {
      const [, ind, fence, lang] = m;
      const body = [];
      i += 1;
      while (i < lines.length && !(lines[i].trim().startsWith(fence[0].repeat(fence.length)) && lines[i].trim().replace(/[`~]/g, "") === "")) {
        body.push(lines[i]);
        i += 1;
      }
      i += 1; // closing fence
      const code = dedent(body, ind.length).join("\n");
      out += `<pre><code${lang ? ` class="language-${escapeHtml(lang)}"` : ""}>${escapeHtml(code)}</code></pre>\n`;
    } else if ((m = HEADING.exec(line))) {
      const level = m[1].length;
      const text = m[2];
      const id = ctx.uniqueId(slug(plainText(text)));
      ctx.headings.push({ level, text: plainText(text), id });
      out += `<h${level} id="${escapeHtml(id)}">${inline(text, ctx)}</h${level}>\n`;
      i += 1;
    } else if (RULE.test(line)) {
      out += "<hr>\n";
      i += 1;
    } else if (/^\s*>/.test(line)) {
      const body = [];
      while (i < lines.length && lines[i].trim() !== "" && (/^\s*>/.test(lines[i]) || !startsBlock(lines[i]))) {
        body.push(lines[i].replace(/^\s*>\s?/, ""));
        i += 1;
      }
      out += `<blockquote>\n${blocks(body, ctx)}</blockquote>\n`;
    } else if (BULLET.test(line) || ORDERED.test(line)) {
      const r = list(lines, i, ctx);
      out += r.html;
      i = r.next;
    } else if (line.includes("|") && i + 1 < lines.length && TABLE_SEP.test(lines[i + 1])) {
      const head = splitRow(line);
      const align = splitRow(lines[i + 1]).map((c) => (c.startsWith(":") && c.endsWith(":") ? "center" : c.endsWith(":") ? "right" : ""));
      i += 2;
      const rows = [];
      while (i < lines.length && lines[i].trim() !== "" && lines[i].includes("|")) {
        rows.push(splitRow(lines[i]));
        i += 1;
      }
      const cell = (tag, c, k) => `<${tag}${align[k] ? ` style="text-align:${align[k]}"` : ""}>${inline(c, ctx)}</${tag}>`;
      out += '<div class="table"><table>\n<thead><tr>' + head.map((c, k) => cell("th", c, k)).join("") + "</tr></thead>\n<tbody>\n";
      for (const r of rows) out += "<tr>" + head.map((_, k) => cell("td", r[k] ?? "", k)).join("") + "</tr>\n";
      out += "</tbody></table></div>\n";
    } else {
      const para = [];
      while (i < lines.length && lines[i].trim() !== "" && !(para.length && startsBlock(lines[i]))) {
        if (para.length && lines[i].includes("|") && i + 1 < lines.length && TABLE_SEP.test(lines[i + 1])) break;
        para.push(lines[i].trim());
        i += 1;
      }
      out += `<p>${inline(para.join("\n"), ctx)}</p>\n`;
    }
  }
  return out;
}

function list(lines, start, ctx) {
  const first = BULLET.exec(lines[start]) || ORDERED.exec(lines[start]);
  const ordered = !BULLET.test(lines[start]);
  const baseIndent = first[1].length;
  const items = [];
  let i = start;
  let loose = false;
  while (i < lines.length) {
    const m = (ordered ? ORDERED : BULLET).exec(lines[i]);
    if (!m || m[1].length !== baseIndent) break;
    const contentIndent = lines[i].length - m[3].length;
    const body = [m[3]];
    i += 1;
    let sawBlank = false;
    while (i < lines.length) {
      const l = lines[i];
      if (l.trim() === "") {
        body.push("");
        sawBlank = true;
        i += 1;
        continue;
      }
      const ind = indentOf(l);
      if (ind >= contentIndent || (ind > baseIndent && !sawBlank)) {
        body.push(ind >= contentIndent ? dedent([l], contentIndent)[0] : l.trim());
        i += 1;
        sawBlank = false;
        continue;
      }
      if (!sawBlank && !startsBlock(l)) {
        body.push(l.trim()); // lazy continuation of the paragraph
        i += 1;
        continue;
      }
      break;
    }
    while (body.length && body[body.length - 1] === "") body.pop();
    // A blank line between items, or inside one before more text, makes the list loose.
    if (lines[i - 1] !== undefined && lines[i - 1].trim() === "" && i < lines.length) {
      const next = (ordered ? ORDERED : BULLET).exec(lines[i]);
      if (next && next[1].length === baseIndent) loose = true;
    }
    if (body.some((l, k) => l === "" && k > 0 && body[k + 1] && !startsBlock(body[k + 1]) && indentOf(body[k + 1]) === 0)) loose = true;
    items.push({ body, start: m[2] });
    // blank lines before the next item
    while (i < lines.length && lines[i].trim() === "") {
      const n = lines.slice(i).find((l) => l.trim() !== "");
      const nm = n && (ordered ? ORDERED : BULLET).exec(n);
      if (nm && nm[1].length === baseIndent) {
        loose = true;
        i += 1;
      } else break;
    }
  }
  const tag = ordered ? "ol" : "ul";
  const startAttr = ordered && first[2] !== "1" ? ` start="${Number(first[2])}"` : "";
  let html = `<${tag}${startAttr}>\n`;
  for (const it of items) {
    let inner = blocks(it.body, ctx);
    if (!loose) inner = inner.replace(/^<p>([\s\S]*?)<\/p>\n/, "$1\n");
    html += `<li>${inner.trimEnd()}</li>\n`;
  }
  html += `</${tag}>\n`;
  return { html, next: i };
}

/**
 * Renders Markdown to HTML. `resolveLink(target)` may rewrite link targets
 * (return null to drop the link and keep its text). Returns the HTML, the
 * first level-1 heading as the title, and every heading with its id.
 */
export function render(markdown, { resolveLink } = {}) {
  const seen = new Map();
  const ctx = {
    resolveLink,
    headings: [],
    uniqueId(id) {
      const base = id || "section";
      const n = seen.get(base) ?? 0;
      seen.set(base, n + 1);
      return n === 0 ? base : `${base}-${n}`;
    },
  };
  const lines = markdown.replace(/\r\n?/g, "\n").split("\n");
  const html = blocks(lines, ctx);
  const h1 = ctx.headings.find((h) => h.level === 1);
  return { html, title: h1 ? h1.text : null, headings: ctx.headings };
}
