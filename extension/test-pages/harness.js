// Dev only: stands in for the extension's `chrome` object so scan.js can be
// tried on a normal page against a real `oe serve`:
//   open http://127.0.0.1:8750/test-pages/news.html#token=<token>&api=http://127.0.0.1:8741
import { hitsFromMatch } from "../dist/text.js";

const params = new URLSearchParams(location.hash.slice(1));
const token = params.get("token") ?? "";
const api = params.get("api") ?? "http://127.0.0.1:8730";

window.chrome = {
  runtime: {
    sendMessage: async (msg) => {
      if (msg.type === "oe-match") {
        const res = await fetch(`${api}/v1/match`, {
          method: "POST",
          headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
          body: JSON.stringify({ names: msg.names, tickers: msg.tickers }),
        });
        if (!res.ok) return { ok: false, error: `oe serve answered ${res.status}` };
        return { ok: true, hits: hitsFromMatch(await res.json()) };
      }
      window.__opened = msg.open;
      return { ok: true };
    },
  },
};
window.__runScan = async () => {
  const code = await (await fetch("../dist/scan.js")).text();
  (0, eval)(code);
};
