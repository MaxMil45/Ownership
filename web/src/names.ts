// Names as filed are often in capitals ("WORKDAY, INC.", "GARRETT MARK").
// For display only, they are put in ordinary case; the filed spelling stays
// available (shown on hover) and is never changed in the data.

/** Words kept in capitals: legal forms, roman numerals, common acronyms. */
const KEEP_UPPER = new Set([
  "LLC", "LP", "LLP", "PLC", "NV", "SA", "AG", "SE", "AB", "ASA", "BV", "GP",
  "II", "III", "IV", "VI", "VII", "VIII", "IX", "XI", "XII",
  "USA", "US", "UK", "ETF", "REIT", "NA", "ADR", "IP", "AI", "TV", "HR", "IT",
  "JP", "BNY", "UBS", "BMO", "HSBC", "RBC", "TD", "KKR", "AQR", "MFS", "ESG",
  "CEO", "CFO", "DBA", "FBO", "TTEE", "UTA", "IRA",
]);

/** Vowel-less words that read as ordinary words, not acronyms. */
const SPECIAL: Record<string, string> = { LTD: "Ltd", JR: "Jr", SR: "Sr", MR: "Mr", MRS: "Mrs", DR: "Dr", ST: "St", MT: "Mt" };

/** Small words kept lower case inside a name. */
const KEEP_LOWER = new Set(["of", "and", "the", "for", "de", "la", "du", "von", "van", "der"]);

function caseWord(word: string, first: boolean): string {
  // Split off punctuation around the letters ("INC.," -> "INC" + ".,").
  const m = /^([^A-Za-z0-9]*)([A-Za-z0-9'&]*)(.*)$/.exec(word);
  if (!m) return word;
  const [, lead, core, rest] = m;
  if (!core) return word;
  const upper = core.toUpperCase();
  let out: string;
  if (SPECIAL[upper]) {
    out = SPECIAL[upper]!;
  } else if (KEEP_UPPER.has(upper) || core.includes("&") || core.length === 1 || !/[AEIOUY]/.test(upper)) {
    // Initials and vowel-less abbreviations ("T", "JPMORGAN" has vowels, "CVS" not).
    out = upper;
  } else if (!first && KEEP_LOWER.has(core.toLowerCase())) {
    out = core.toLowerCase();
  } else {
    out = core.charAt(0).toUpperCase() + core.slice(1).toLowerCase();
    // MCDONALD -> McDonald, O'BRIEN -> O'Brien.
    out = out.replace(/^Mc([a-z])/, (_, c: string) => `Mc${c.toUpperCase()}`);
    out = out.replace(/'([a-z])/g, (_, c: string) => `'${c.toUpperCase()}`);
  }
  return `${lead}${out}${rest}`;
}

/**
 * A name in ordinary case if it was filed all in capitals; otherwise as
 * filed. Words with slashes or digits ("U/T/A", "7/14/88") are left alone.
 */
export function displayName(name: string): string {
  if (!/[A-Z]/.test(name) || /[a-z]/.test(name)) return name;
  return name
    .split(/(\s+)/)
    .map((w, i) =>
      /^\s+$/.test(w) || /[/\d]/.test(w)
        ? w
        : // Each half of a hyphenated name on its own: CLEVELAND-CLIFFS -> Cleveland-Cliffs.
          w
            .split("-")
            .map((part, j) => caseWord(part, i === 0 && j === 0))
            .join("-"),
    )
    .join("");
}
