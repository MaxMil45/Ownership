// Where oe serve is and its token.

import { loadSettings, saveSettings, status } from "./api.js";
import { checkBaseUrl, checkToken, count, siteToPattern } from "./text.js";

const base = document.getElementById("base") as HTMLInputElement;
const token = document.getElementById("token") as HTMLInputElement;
const msg = document.getElementById("msg") as HTMLElement;

function say(text: string, bad = false): void {
  msg.textContent = text;
  msg.className = bad ? "error" : "notice";
}

void loadSettings().then((s) => {
  base.value = s.baseUrl;
  token.value = s.token;
});

document.getElementById("form")?.addEventListener("submit", async (e) => {
  e.preventDefault();
  const b = checkBaseUrl(base.value);
  if ("error" in b) return say(b.error, true);
  const t = checkToken(token.value);
  if (!t) return say("The token is 64 letters and digits: the contents of data\\serve\\token.txt.", true);
  const settings = { baseUrl: b.ok, token: t };
  say("Checking…");
  try {
    const st = await status(settings);
    await saveSettings(settings);
    say(`Saved. Connected: ${count(st.filings)} filings, data to ${st.latest_accepted?.slice(0, 10) ?? "?"}.`);
  } catch (err) {
    say(`Not saved: ${err instanceof Error ? err.message : String(err)}`, true);
  }
});

// ---- sites where names are marked without a click --------------------------

const siteForm = document.getElementById("siteform") as HTMLFormElement;
const siteInput = document.getElementById("site") as HTMLInputElement;
const siteList = document.getElementById("sites") as HTMLUListElement;
const siteMsg = document.getElementById("sitemsg") as HTMLElement;

function siteSay(text: string, bad = false): void {
  siteMsg.textContent = text;
  siteMsg.className = bad ? "error" : "notice";
}

const scriptId = (host: string): string => `oe-auto-${host}`;

async function savedSites(): Promise<string[]> {
  const s = await chrome.storage.local.get(["autoSites"]);
  return Array.isArray(s.autoSites) ? s.autoSites.filter((h): h is string => typeof h === "string") : [];
}

async function drawSites(): Promise<void> {
  const sites = await savedSites();
  siteList.textContent = "";
  for (const host of sites) {
    const li = document.createElement("li");
    li.append(document.createTextNode(`${host} `));
    const b = document.createElement("button");
    b.type = "button";
    b.className = "link";
    b.textContent = "Remove";
    b.setAttribute("aria-label", `Remove ${host}`);
    b.addEventListener("click", async () => {
      const p = siteToPattern(host);
      try {
        await chrome.scripting.unregisterContentScripts({ ids: [scriptId(host)] });
      } catch {
        // Not registered: nothing to remove.
      }
      if (!("error" in p)) await chrome.permissions.remove({ origins: [p.pattern] });
      await chrome.storage.local.set({ autoSites: (await savedSites()).filter((h) => h !== host) });
      siteSay(`${host} removed.`);
      await drawSites();
    });
    li.append(b);
    siteList.append(li);
  }
  if (sites.length === 0) siteList.textContent = "No sites added: names are marked only when you click the button.";
}

siteForm.addEventListener("submit", async (e) => {
  e.preventDefault();
  const p = siteToPattern(siteInput.value);
  if ("error" in p) return siteSay(p.error, true);
  const known = await savedSites();
  if (known.includes(p.host)) return siteSay(`${p.host} is already added.`);
  // The browser shows its own permission prompt for exactly this site.
  const granted = await chrome.permissions.request({ origins: [p.pattern] });
  if (!granted) return siteSay("Not added: the browser permission was not given.", true);
  try {
    try {
      await chrome.scripting.unregisterContentScripts({ ids: [scriptId(p.host)] });
    } catch {
      // Not previously registered.
    }
    await chrome.scripting.registerContentScripts([
      { id: scriptId(p.host), js: ["scan.js"], matches: [p.pattern], runAt: "document_idle", persistAcrossSessions: true },
    ]);
  } catch (err) {
    return siteSay(`Could not register scanner for ${p.host}: ${err instanceof Error ? err.message : String(err)}`, true);
  }
  await chrome.storage.local.set({ autoSites: [...known, p.host] });
  siteInput.value = "";
  siteSay(`${p.host} added: names are marked when its pages load.`);
  await drawSites();
});

void drawSites();
