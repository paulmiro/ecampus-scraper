use anyhow::{Context, Error};
use reqwest::{Client, Url};

pub async fn request_page(url: &str, client: &Client) -> Result<String, Error> {
    Ok(request_page_with_url(url, client).await?.1)
}

/// Like [`request_page`], but also returns the url the request was redirected to.
pub async fn request_page_with_url(url: &str, client: &Client) -> Result<(Url, String), Error> {
    let response = client
        .get(url)
        .send()
        .await
        .context("Could not send request")?
        .error_for_status()
        .context("Server returned an error")?;
    let final_url = response.url().clone();
    let text = response
        .text()
        .await
        .context("Could not read response text")?;

    Ok((final_url, text))
}
