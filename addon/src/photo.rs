//! A recipe's photo, fetched from Mealie and made ready for the device: cropped to the picture
//! zone, scaled to it, dithered to 16 greys and packed at 4 bits a pixel, then compressed.
//!
//! Mealie's pictures need no login, so the fetch is a plain HTTP GET to the address of the option
//! `mealie_url`. Without the option there is no handler, and the screen's request is answered
//! unknown. A picture that cannot be had or made is no photo: the answer says why.

use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, LazyLock};

use protocol::cooking::{PHOTO_MESSAGE_MAX, Photo, RecipeId};
use protocol::{ActResult, Action, ToDevice};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Semaphore;

use crate::actions::{Actions, Kind};
use crate::cooking::{fnv1a, hyphenated};

/// The picture zone of a recipe page, in pixels.
pub const ZONE: (u16, u16) = (404, 304);
/// The most pictures decoded at once, add-on wide.
pub const DECODES_MAX: usize = 2;
/// The decodes that may start.
static DECODES: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(DECODES_MAX)));
/// The most bytes of a picture taken from Mealie.
const FETCHED_MAX: usize = 16 * 1024 * 1024;
/// The most pixels a picture may have before it is decoded: 4 bytes each are held while it is.
const SOURCE_PIXELS_MAX: u64 = 16_000_000;
/// The most the answer's head, status and headers, may take, give or take a read.
const HEAD_MAX: usize = 16 * 1024;

/// Adds the photo read to `actions`, from the Mealie at `url`.
pub fn reads(actions: Actions, url: MealieUrl) -> Actions {
    let url = Arc::new(url);
    actions.on(Kind::Photo, false, move |action, bulk| {
        let url = url.clone();
        Box::pin(async move {
            let Action::Photo { id, rev: held } = action else {
                return ActResult::Unknown;
            };
            let prepared = match photo(&url, id, ZONE).await {
                Ok(prepared) => prepared,
                Err(Refused::NotFound) => {
                    log::debug!("photo: the recipe has no picture");
                    return ActResult::Changed;
                }
                Err(e) => {
                    log::warn!("photo: no photo for a recipe: {e}");
                    return e.answer();
                }
            };
            if prepared.rev == held {
                log::trace!("photo: the device holds the photo");
                return ActResult::Done;
            }
            match prepared.message(id) {
                Ok(frame) => {
                    if bulk.send_frame(frame).await {
                        ActResult::Done
                    } else {
                        ActResult::TimedOut
                    }
                }
                Err(e) => {
                    log::error!("photo: the photo cannot be sent: {e}");
                    ActResult::Home
                }
            }
        })
    })
}

/// Where Mealie is: the option `mealie_url`, which names a host over plain HTTP.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MealieUrl {
    host: String,
    port: u16,
    /// The path Mealie is served under, with no trailing slash: empty for the root.
    base: String,
}

impl MealieUrl {
    /// `http://host`, with an optional port and path, and nothing else.
    pub fn parse(text: &str) -> Result<Self, String> {
        let bad = |why: &str| format!("the option mealie_url {why}");
        let rest = text
            .strip_prefix("http://")
            .ok_or_else(|| bad("must start with http://: pictures are fetched over plain HTTP"))?;
        let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        if !text.is_ascii()
            || authority.contains('@')
            || path.contains(['?', '#'])
            || text.contains(char::is_whitespace)
        {
            return Err(bad(
                "must be an ASCII address with no login, query or spaces",
            ));
        }
        // An IPv6 host is bracketed whole; no other host holds a colon or a bracket.
        let (host, port) = match authority.strip_prefix('[') {
            Some(rest) => {
                let (inner, after) = rest
                    .split_once(']')
                    .ok_or_else(|| bad("has a bracket that is not closed"))?;
                if !inner.contains(':') || inner.contains('[') {
                    return Err(bad("has brackets round something that is no IPv6 address"));
                }
                match after {
                    "" => (inner, None),
                    port => (
                        inner,
                        Some(
                            port.strip_prefix(':')
                                .ok_or_else(|| bad("has text after its brackets"))?,
                        ),
                    ),
                }
            }
            None => match authority.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (authority, None),
            },
        };
        if host.is_empty() {
            return Err(bad("has no host"));
        }
        if !authority.starts_with('[') && authority.contains(['[', ']']) {
            return Err(bad("has a bracket outside an IPv6 address"));
        }
        let port = match port {
            None => 80,
            Some(port) => port
                .parse()
                .map_err(|_| bad("has a port that is no number"))?,
        };
        Ok(MealieUrl {
            host: host.to_string(),
            port,
            base: path.trim_end_matches('/').to_string(),
        })
    }

    /// The `Host` header's value.
    pub fn host_port(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        if self.port == 80 {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }

    fn path(&self, id: RecipeId) -> String {
        format!(
            "{}/api/media/recipes/{}/images/original.webp",
            self.base,
            hyphenated(id)
        )
    }
}

/// Why a recipe has no photo.
#[derive(Debug)]
pub enum Refused {
    /// Mealie has no picture at that address.
    NotFound,
    /// Mealie answered with something other than a picture or a missing one: a redirect to a
    /// login, or a server error.
    Status(u16),
    /// Mealie answered 200 with something that is no WebP picture, such as a login page.
    NotAPicture(String),
    /// The answer is in a form this client does not read, or was cut short.
    Unreadable(&'static str),
    /// A picture over the limits on what is fetched or decoded.
    TooBig(String),
    /// The picture, made ready, would not fit the device's cache slot for it.
    TooLarge {
        bytes: usize,
    },
    /// The read ended before the picture was made.
    Cancelled,
    Io(std::io::Error),
}

impl Refused {
    /// What the device is told: a recipe with no picture is `Changed`, any other failure the
    /// home's.
    fn answer(&self) -> ActResult {
        match self {
            Refused::Io(e) if e.kind() == std::io::ErrorKind::TimedOut => ActResult::TimedOut,
            _ => ActResult::Home,
        }
    }
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::NotFound => f.write_str("Mealie has no picture for it (404)"),
            Refused::Status(code) => write!(f, "Mealie answered {code}, not a picture"),
            Refused::NotAPicture(why) => {
                write!(
                    f,
                    "what Mealie sent is no WebP picture (a login page?): {why}"
                )
            }
            Refused::Unreadable(why) => write!(f, "Mealie's answer is not read: {why}"),
            Refused::TooBig(why) => write!(f, "the picture is too big: {why}"),
            Refused::TooLarge { bytes } => write!(
                f,
                "the prepared photo is over the device's slot of {PHOTO_MESSAGE_MAX} bytes ({bytes})"
            ),
            Refused::Cancelled => f.write_str("the read ended first"),
            Refused::Io(e) => write!(f, "cannot reach Mealie: {e}"),
        }
    }
}

/// Fetches the recipe's picture and prepares it for a zone of `zone` pixels.
async fn photo(url: &MealieUrl, id: RecipeId, zone: (u16, u16)) -> Result<Prepared, Refused> {
    let body = fetch(url, &url.path(id)).await?;
    let fetched = body.len();
    let permit = DECODES
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| Refused::Unreadable("no decode may start"))?;
    // A blocking task cannot be aborted: dropping this future tells it to stop between steps.
    let live = Arc::new(AtomicBool::new(true));
    let _stop = Stop(live.clone());
    let prepared = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        prepare_while(&body, zone, &live)
    })
    .await
    .map_err(|_| Refused::Unreadable("the picture's preparation stopped"))??;
    log::debug!(
        "photo: {fetched} bytes fetched, {} packed, {} compressed",
        prepared.packed,
        prepared.pixels.len()
    );
    Ok(prepared)
}

/// Clears the flag when dropped.
struct Stop(Arc<AtomicBool>);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(false, Relaxed);
    }
}

/// How many decodes may start now.
pub fn decodes_free() -> usize {
    DECODES.available_permits()
}

/// A plain `GET`: the body of a 200 answer. Anything the answer says that this does not read
/// is refused, not guessed at.
async fn fetch(url: &MealieUrl, path: &str) -> Result<Vec<u8>, Refused> {
    let mut stream = TcpStream::connect((url.host.as_str(), url.port))
        .await
        .map_err(Refused::Io)?;
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {}\r\nAccept: image/webp\r\n\
         Accept-Encoding: identity\r\nConnection: close\r\n\r\n",
        url.host_port()
    );
    stream
        .write_all(request.as_bytes())
        .await
        .map_err(Refused::Io)?;
    // The head first, then exactly the body it declares: a server may keep the connection open.
    let mut answer = Vec::new();
    let (status, headers, at) = loop {
        if let Some(head) = split(&answer)? {
            break head;
        }
        let read = stream.read_buf(&mut answer).await.map_err(Refused::Io)?;
        if read == 0 {
            return Err(Refused::Unreadable("no head"));
        }
    };
    match status {
        200 => {}
        404 => return Err(Refused::NotFound),
        other => return Err(Refused::Status(other)),
    }
    let header = |name: &str| {
        headers.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.trim().eq_ignore_ascii_case(name).then(|| value.trim())
        })
    };
    if header("transfer-encoding").is_some() {
        return Err(Refused::Unreadable("a chunked body"));
    }
    if header("content-encoding").is_some_and(|e| !e.eq_ignore_ascii_case("identity")) {
        return Err(Refused::Unreadable("a compressed body"));
    }
    let declared = match header("content-length") {
        None => None,
        Some(n) => Some(
            n.parse::<usize>()
                .map_err(|_| Refused::Unreadable("a length that is no number"))?,
        ),
    };
    if declared.is_some_and(|n| n > FETCHED_MAX) {
        return Err(Refused::TooBig(format!("over {FETCHED_MAX} bytes")));
    }
    let mut body = answer.split_off(at);
    match declared {
        Some(n) => {
            while body.len() < n {
                if stream.read_buf(&mut body).await.map_err(Refused::Io)? == 0 {
                    return Err(Refused::Unreadable("a body cut short"));
                }
            }
            body.truncate(n);
        }
        // No length: the body ends when the server closes.
        None => {
            let room = (FETCHED_MAX + 1 - body.len().min(FETCHED_MAX)) as u64;
            (&mut stream)
                .take(room)
                .read_to_end(&mut body)
                .await
                .map_err(Refused::Io)?;
            if body.len() > FETCHED_MAX {
                return Err(Refused::TooBig(format!("over {FETCHED_MAX} bytes")));
            }
        }
    }
    Ok(body)
}

/// The status, the header lines and where the body starts, once the head has arrived.
fn split(answer: &[u8]) -> Result<Option<(u16, String, usize)>, Refused> {
    let Some(end) = answer.windows(4).position(|w| w == b"\r\n\r\n") else {
        return if answer.len() > HEAD_MAX {
            Err(Refused::Unreadable("a head too long"))
        } else {
            Ok(None)
        };
    };
    let head = std::str::from_utf8(&answer[..end])
        .map_err(|_| Refused::Unreadable("a head that is not text"))?;
    let (status_line, headers) = head.split_once("\r\n").unwrap_or((head, ""));
    let status = status_line
        .strip_prefix("HTTP/1.")
        .and_then(|rest| rest.split(' ').nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or(Refused::Unreadable("no status"))?;
    Ok(Some((status, headers.to_string(), end + 4)))
}

/// A photo made ready: the zone's rows as 4-bit levels, compressed.
#[derive(Debug, PartialEq, Eq)]
pub struct Prepared {
    /// A hash of the packed rows.
    pub rev: u32,
    pub width: u16,
    pub height: u16,
    /// zlib of the packed rows.
    pub pixels: Vec<u8>,
    /// The packed rows' size, before compression.
    pub packed: usize,
}

impl Prepared {
    /// The `ToDevice::Photo` frame, refused if it would not fit the device's slot for one.
    pub fn message(&self, id: RecipeId) -> Result<Vec<u8>, Refused> {
        let message = ToDevice::Photo(Photo {
            id,
            rev: self.rev,
            width: self.width,
            height: self.height,
            pixels: &self.pixels,
        });
        let mut buf = vec![0; PHOTO_MESSAGE_MAX + 64];
        match protocol::encode_into(&message, &mut buf) {
            Ok(len) => {
                buf.truncate(len);
                Ok(buf)
            }
            Err(_) => Err(Refused::TooLarge {
                bytes: self.pixels.len(),
            }),
        }
    }
}

/// Decodes a WebP picture, crops it to the aspect of the zone, scales it to the zone, dithers it
/// to 16 greys and packs and compresses it.
pub fn prepare(webp: &[u8], zone: (u16, u16)) -> Result<Prepared, Refused> {
    prepare_while(webp, zone, &AtomicBool::new(true))
}

/// [`prepare`], stopping between its steps with [`Refused::Cancelled`] once `live` is false.
pub fn prepare_while(
    webp: &[u8],
    (width, height): (u16, u16),
    live: &AtomicBool,
) -> Result<Prepared, Refused> {
    let check = || live.load(Relaxed).then_some(()).ok_or(Refused::Cancelled);
    check()?;
    let (grey, w, h) = decode(webp)?;
    check()?;
    let zone = scale(&grey, w, h, usize::from(width), usize::from(height));
    check()?;
    let packed = pack(&zone, usize::from(width));
    check()?;
    Ok(Prepared {
        // 0 is the device's "holds none".
        rev: fnv1a(&packed).max(1),
        width,
        height,
        packed: packed.len(),
        pixels: miniz_oxide::deflate::compress_to_vec_zlib(&packed, 6),
    })
}

/// The picture's grey, 0 black to 255 white, and its size. Transparency is paper.
fn decode(webp: &[u8]) -> Result<(Vec<u8>, usize, usize), Refused> {
    let not = |e: image_webp::DecodingError| Refused::NotAPicture(e.to_string());
    let mut decoder = image_webp::WebPDecoder::new(Cursor::new(webp)).map_err(not)?;
    if decoder.is_animated() {
        return Err(Refused::Unreadable("an animated picture"));
    }
    let (w, h) = decoder.dimensions();
    if u64::from(w) * u64::from(h) > SOURCE_PIXELS_MAX {
        return Err(Refused::TooBig(format!("{w} x {h} pixels")));
    }
    let size = decoder
        .output_buffer_size()
        .ok_or_else(|| Refused::TooBig(format!("{w} x {h} pixels")))?;
    let mut raw = vec![0; size];
    decoder.read_image(&mut raw).map_err(not)?;
    let step = if decoder.has_alpha() { 4 } else { 3 };
    let grey = raw
        .chunks_exact(step)
        .map(|p| {
            let alpha = if step == 4 { u32::from(p[3]) } else { 255 };
            let over_paper = |c: u8| (u32::from(c) * alpha + 255 * (255 - alpha)) / 255;
            ((77 * over_paper(p[0]) + 150 * over_paper(p[1]) + 29 * over_paper(p[2])) / 256) as u8
        })
        .collect();
    Ok((grey, w as usize, h as usize))
}

/// The middle of the picture that has the zone's aspect, averaged down to the zone's size.
fn scale(grey: &[u8], w: usize, h: usize, zw: usize, zh: usize) -> Vec<u8> {
    let (cw, ch) = if w * zh > h * zw {
        ((h * zw / zh).max(1), h)
    } else {
        (w, (w * zh / zw).max(1))
    };
    let (cx, cy) = ((w - cw) / 2, (h - ch) / 2);
    let span = |i: usize, len: usize, zone: usize| {
        let from = i * len / zone;
        (from, ((i + 1) * len / zone).max(from + 1).min(len))
    };
    let mut zone = Vec::with_capacity(zw * zh);
    for y in 0..zh {
        let (y0, y1) = span(y, ch, zh);
        for x in 0..zw {
            let (x0, x1) = span(x, cw, zw);
            let mut sum = 0u32;
            for row in y0..y1 {
                let start = (cy + row) * w + cx;
                sum += grey[start + x0..start + x1]
                    .iter()
                    .map(|g| u32::from(*g))
                    .sum::<u32>();
            }
            zone.push((sum / ((y1 - y0) * (x1 - x0)) as u32) as u8);
        }
    }
    zone
}

/// 4 x 4 ordered-dither matrix.
const BAYER: [[u32; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// Dithers the zone's grey to levels 0 (black) to 15 (white) and packs each row, the first
/// pixel of a pair in the high nibble, the row ending on a whole byte.
fn pack(zone: &[u8], width: usize) -> Vec<u8> {
    let mut packed = Vec::with_capacity(zone.len() / 2 + 1);
    for (y, row) in zone.chunks(width).enumerate() {
        for (x, pair) in row.chunks(2).enumerate() {
            let level = |i: usize, grey: u8| {
                let threshold = BAYER[y % 4][(x * 2 + i) % 4] * 16 + 8;
                ((u32::from(grey) * 15 + threshold) / 255).min(15) as u8
            };
            let low = pair.get(1).map_or(0, |g| level(1, *g));
            packed.push(level(0, pair[0]) << 4 | low);
        }
    }
    packed
}
