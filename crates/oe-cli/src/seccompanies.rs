//! `oe sec-companies`: the SEC's list of companies with a ticker
//! (`company_tickers.json`, one request) into the database. It names
//! companies that file no Forms 3/4/5, such as foreign issuers and ETF
//! trusts, so 13F holdings of them can be linked (`oe bulk-13f --relink`)
//! and they get a company page.

use std::path::PathBuf;

pub const DEFAULT_FILE: &str = "data/sec/company_tickers.json";
pub const FUNDS_FILE: &str = "data/sec/company_tickers_mf.json";

pub fn sec_companies(argv: &[String]) -> Result<(), String> {
    let mut offline = false;
    let mut file = PathBuf::from(DEFAULT_FILE);
    let mut it = argv.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--offline" => offline = true,
            "--file" => file = super::args::file(&mut it, "--file")?,
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    if !offline {
        download(&file)?;
        download_url(
            oe_edgar::FUND_TICKERS_URL,
            std::path::Path::new(FUNDS_FILE),
            |t| {
                oe_edgar::parse_fund_series(t)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            },
        )?;
    }
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let entries = oe_edgar::parse_company_tickers(&text).map_err(|e| e.to_string())?;
    let rows: Vec<(i64, String, String)> = entries
        .into_iter()
        .map(|e| (e.cik as i64, e.ticker, e.title))
        .collect();
    let url = std::env::var("DATABASE_URL")
        .map_err(|_| "DATABASE_URL is not set (see `oe db-status`)".to_string())?;
    let mut client = oe_store::connect(&url).map_err(|e| e.to_string())?;
    let n = oe_store::replace_sec_companies(
        &mut client,
        &rows,
        oe_edgar::COMPANY_TICKERS_URL,
        &oe_core::sha256_hex(text.as_bytes()),
    )
    .map_err(|e| e.to_string())?;
    let companies: std::collections::HashSet<i64> = rows.iter().map(|r| r.0).collect();
    if let Ok(funds) = std::fs::read_to_string(FUNDS_FILE) {
        let series = oe_edgar::parse_fund_series(&funds).map_err(|e| e.to_string())?;
        let trusts: Vec<(i64, i32)> = series.iter().map(|(c, n)| (*c as i64, *n as i32)).collect();
        oe_store::replace_fund_trusts(&mut client, &trusts).map_err(|e| e.to_string())?;
        println!(
            "{} fund trusts from {FUNDS_FILE}, {} of them running two or more funds (never linked as one company)",
            trusts.len(),
            trusts.iter().filter(|t| t.1 >= 2).count()
        );
    }
    println!(
        "{n} tickers of {} companies stored from {}; run `oe bulk-13f --relink` to link 13F holdings with them",
        companies.len(),
        file.display()
    );
    Ok(())
}

#[cfg(feature = "net")]
fn download(file: &std::path::Path) -> Result<(), String> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let client = oe_edgar::EdgarClient::from_env().map_err(|e| e.to_string())?;
    let text = client
        .get_text(oe_edgar::COMPANY_TICKERS_URL)
        .map_err(|e| e.to_string())?;
    // Checked before it replaces the copy on disk.
    oe_edgar::parse_company_tickers(&text)
        .map_err(|e| format!("the downloaded list does not parse: {e}"))?;
    std::fs::write(file, &text).map_err(|e| format!("{}: {e}", file.display()))
}

#[cfg(feature = "net")]
fn download_url(
    url: &str,
    file: &std::path::Path,
    check: impl Fn(&str) -> Result<(), String>,
) -> Result<(), String> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let client = oe_edgar::EdgarClient::from_env().map_err(|e| e.to_string())?;
    let text = client.get_text(url).map_err(|e| e.to_string())?;
    check(&text).map_err(|e| format!("{url}: {e}"))?;
    std::fs::write(file, &text).map_err(|e| format!("{}: {e}", file.display()))
}

#[cfg(not(feature = "net"))]
fn download_url(
    _url: &str,
    _file: &std::path::Path,
    _check: impl Fn(&str) -> Result<(), String>,
) -> Result<(), String> {
    Err("this build has no network support".into())
}

#[cfg(not(feature = "net"))]
fn download(_file: &std::path::Path) -> Result<(), String> {
    Err("this build has no network support; use --offline with the file already downloaded".into())
}
