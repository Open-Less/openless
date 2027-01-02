use super::*;
use MarketplaceError as Error;
use serde::Deserialize;
use std::io::Cursor;

#[derive(Deserialize)]
struct PublicUser {
    login: String,
    id: u64,
}

impl Client {
    /// A public profile lookup carries no session, cookie or authorization header.
    /// Ignore arbitrary image URLs returned in remote documents.
    pub(super) async fn public_avatar(&self, login: String) -> Result<Vec<u8>, Error> {
        if login.is_empty()
            || login.len() > 39
            || login.starts_with('-')
            || login.ends_with('-')
            || !login
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        {
            return Err(Error::InvalidQuery);
        }
        let info = self
            .send(
                self.requests
                    .get(format!("https://api.github.com/users/{login}")),
                64 * 1024,
            )
            .await?;
        let PublicUser { login: actual, id } =
            serde_json::from_slice(&info).map_err(|_| Error::InvalidResponse)?;
        if !actual.eq_ignore_ascii_case(&login) || id == 0 {
            return Err(Error::InvalidResponse);
        }
        let url = format!("https://avatars.githubusercontent.com/u/{id}?v=4&s=96");
        let bytes = self.send(self.requests.get(url), 512 * 1024).await?;
        let mut reader = image::ImageReader::new(Cursor::new(&bytes[..]))
            .with_guessed_format()
            .map_err(|_| Error::InvalidResponse)?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(512);
        limits.max_image_height = Some(512);
        limits.max_alloc = Some(4 * 1024 * 1024);
        reader.limits(limits);
        let image = reader.decode().map_err(|_| Error::InvalidResponse)?;
        let mut png = Cursor::new(Vec::new());
        image
            .write_to(&mut png, image::ImageFormat::Png)
            .map_err(|_| Error::InvalidResponse)?;
        Ok(png.into_inner())
    }
}
