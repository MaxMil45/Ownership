// The toolbar popup: one search box; results below; and the button that
// marks names and tickers on the page you are looking at.

import { loadSettings } from "./api.js";
import { search } from "./render.js";
import { cleanQuery } from "./text.js";

const form = document.getElementById("form") as HTMLFormElement;
const input = document.getElementById("q") as HTMLInputElement;
const out = document.getElementById("out") as HTMLElement;
const find = document.getElementById("find") as HTMLButtonElement;
const findMsg = document.getElementById("findmsg") as HTMLElement;

document.getElementById("options")?.addEventListener("click", () => void chrome.runtime.openOptionsPage());

form.addEventListener("submit", (e) => {
  e.preventDefault();
  const q = cleanQuery(input.value);
  if (q) void search(q, out);
});

// The scanner runs in the page you are on (permitted by clicking here); a
// second click takes the underlines away.
find.addEventListener("click", async () => {
  find.disabled = true;
  findMsg.textContent = "";
  try {
    const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
    if (!tab?.id || !tab.url || !/^https?:\/\//.test(tab.url)) {
      findMsg.textContent = "This page cannot be scanned (only normal web pages).";
      return;
    }
    await chrome.scripting.executeScript({ target: { tabId: tab.id }, files: ["scan.js"] });
    window.close();
  } catch (e) {
    findMsg.textContent = `Cannot scan this page: ${e instanceof Error ? e.message : String(e)}`;
  } finally {
    find.disabled = false;
  }
});

void loadSettings().then((s) => {
  if (!s.token) {
    out.textContent = "";
    const p = document.createElement("div");
    p.className = "notice";
    p.textContent = "First paste the token oe serve uses: click Options.";
    out.append(p);
  }
});
