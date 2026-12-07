use anyhow::{Context, Ok, Result};
use reqwest::cookie::Jar;
use reqwest::redirect::Policy;
use reqwest::Url;
use reqwest::Client;
use serde_json::to_string;
use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;

/// `cookie_header` is a `Cookie` request header value, e.g. "a=1; b=2".
pub fn session_store(cookie_header: &str, session_file: &PathBuf) -> Result<()> {
    let cookies: HashMap<String, String> = cookie_header
        .split(';')
        .filter_map(|pair| {
            let (name, value) = pair.split_once('=')?;
            Some((name.trim().to_string(), value.trim().to_string()))
        })
        .collect();

    let mut file = File::create(session_file).context("Could not create session file")?;
    file.write_all(
        to_string(&cookies)
            .context("Could not serialize cookies")?
            .as_bytes(),
    )
    .context("Could not write to session file")?;

    Ok(())
}

fn session_load_json(session_file: &PathBuf) -> Result<HashMap<String, String>> {
    let file = File::open(session_file).context("Could not open session file")?;

    let cookies: HashMap<String, String> =
        serde_json::from_reader(file).context("Could not read session file")?;

    Ok(cookies)
}

pub fn load_session(
    redirect: Policy,
    print_cookies: bool,
    session_file: &PathBuf,
) -> Result<Client> {
    let url = Url::parse("https://ecampus.uni-bonn.de").unwrap();
    let cookies = session_load_json(session_file)?;

    let jar = Jar::default();
    if print_cookies {
        println!("Cookies loaded: {}", cookies.keys().cloned().collect::<Vec<_>>().join(", "));
    }
    // add_cookie_str parses a single Set-Cookie value, so each cookie is added separately
    for (key, value) in cookies {
        jar.add_cookie_str(&format!("{}={}", key, value), &url);
    }

    let client = Client::builder()
        .redirect(redirect)
        .cookie_store(true)
        .cookie_provider(jar.into())
        .build()
        .unwrap();

    Ok(client)
}

pub fn session_available(session_file: &PathBuf) -> bool {
    let file = File::open(session_file);
    file.is_ok()
}
