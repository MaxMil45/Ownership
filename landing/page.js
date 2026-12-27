(function () {
  "use strict";
  document.documentElement.classList.add("js");

  // Days are counted from 9 February 2026, the left edge of the replay.
  var START = Date.UTC(2026, 1, 9), LAST = 50;
  var range = document.getElementById("day");
  var replay = document.querySelector(".replay");
  var say = document.getElementById("say");
  var steps = Array.prototype.slice.call(document.querySelectorAll(".steps button"));
  var fmt = new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "long", timeZone: "UTC" });
  var name = function (d) { return fmt.format(new Date(START + d * 864e5)); };

  var ALVEREZ_BUYS = 8, ALVEREZ_PUBLIC = 9, CEO_BUYS = 32, CEO_PUBLIC = 35, FIXED = 43;

  function story(d) {
    if (d < ALVEREZ_BUYS) return "One insider holding is on file, reported in November.";
    if (d < ALVEREZ_PUBLIC) return "Devon Alverez, a director, buys shares today. The report comes out tomorrow.";
    if (d < CEO_BUYS) return "Two insider holdings are on file. Nothing else has been reported.";
    if (d < CEO_PUBLIC) return "The chief executive has bought shares, but the public cannot see it yet.";
    if (d < FIXED) return "The purchase is public: 1,200 shares bought, 8,200 held. Both numbers will turn out wrong.";
    return "A correction is filed: 1,500 shares bought, 8,500 held. The first report stays on file next to it.";
  }

  function span(el, a, b, now) {
    var end = Math.min(b, now);
    el.hidden = end <= a;
    el.style.setProperty("--a", a / LAST);
    el.style.setProperty("--b", Math.max(end, a) / LAST);
  }
  var bar = function (id) { return document.getElementById(id); };
  function held(id, html, none) {
    var el = bar(id);
    if (el.innerHTML !== html) el.innerHTML = html;
    el.classList.toggle("none", !!none);
  }

  function show(d) {
    range.value = d;
    replay.style.setProperty("--now", d / LAST);
    say.innerHTML = "<strong>" + name(d) + "</strong> <span>" + story(d) + "</span>";
    range.setAttribute("aria-valuetext", name(d) + ". " + story(d));
    span(bar("t-known"), 0, LAST, d);
    span(bar("a-hid"), ALVEREZ_BUYS, ALVEREZ_PUBLIC, d);
    span(bar("a-known"), ALVEREZ_PUBLIC, LAST, d);
    span(bar("m-hid"), CEO_BUYS, CEO_PUBLIC, d);
    span(bar("m-old"), CEO_PUBLIC, FIXED, d);
    span(bar("m-known"), FIXED, LAST, d);
    // Until the correction arrives, nothing marks the first report as wrong.
    bar("m-old").className = d < FIXED ? "known" : "old";
    if (d < ALVEREZ_PUBLIC) held("a-held", "<b>Nothing filed</b>", true);
    else held("a-held", "<b>3,100</b><span>shares</span>");
    if (d < CEO_PUBLIC) held("m-held", "<b>Nothing filed</b>", true);
    else if (d < FIXED) held("m-held", "<b>8,200</b><span>shares</span>");
    else held("m-held", "<s>8,200</s> <b>8,500</b><span>shares, corrected</span>");
    steps.forEach(function (b) {
      b.setAttribute("aria-pressed", String(d >= +b.dataset.from && d < +b.dataset.to));
    });
  }

  var frame = 0;
  function stop() { cancelAnimationFrame(frame); }
  function sweep(from, to, ms) {
    stop();
    if (matchMedia("(prefers-reduced-motion: reduce)").matches || document.hidden) { show(to); return; }
    var t0 = performance.now();
    (function tick(t) {
      var p = Math.min(1, Math.max(0, (t - t0) / ms));
      show(Math.round(from + (to - from) * (1 - Math.pow(1 - p, 3))));
      if (p < 1) frame = requestAnimationFrame(tick);
    })(t0);
  }
  range.addEventListener("pointerdown", stop);
  range.addEventListener("keydown", stop);
  range.addEventListener("input", function () { stop(); show(+range.value); });
  steps.forEach(function (b) {
    b.addEventListener("click", function () { sweep(+range.value, +b.dataset.from, 500); });
  });
  sweep(0, 36, 1800);

  // Screens of the app
  var tabs = Array.prototype.slice.call(document.querySelectorAll("[role=tab]"));
  function pick(tab, focus) {
    tabs.forEach(function (t) {
      var on = t === tab;
      t.setAttribute("aria-selected", String(on));
      t.tabIndex = on ? 0 : -1;
      document.getElementById(t.getAttribute("aria-controls")).hidden = !on;
    });
    if (focus) tab.focus();
  }
  tabs.forEach(function (t, i) {
    var panel = document.getElementById(t.getAttribute("aria-controls"));
    panel.setAttribute("role", "tabpanel");
    panel.setAttribute("aria-labelledby", t.id);
    t.addEventListener("click", function () { pick(t); });
    t.addEventListener("keydown", function (e) {
      var n = { ArrowRight: i + 1, ArrowLeft: i - 1, Home: 0, End: tabs.length - 1 }[e.key];
      if (n === undefined) return;
      e.preventDefault();
      pick(tabs[(n + tabs.length) % tabs.length], true);
    });
  });
  pick(tabs[0]);

  var copy = document.getElementById("copy");
  copy.addEventListener("click", function () {
    var done = function (text) {
      copy.textContent = text;
      setTimeout(function () { copy.textContent = "Copy"; }, 2000);
    };
    if (!navigator.clipboard) { done("Select the text to copy"); return; }
    navigator.clipboard.writeText(document.getElementById("commands").textContent)
      .then(function () { done("Copied"); }, function () { done("Select the text to copy"); });
  });
})();
