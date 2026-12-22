//! A recipe's photo: a known picture gives known bytes, the picture is cropped and greyed as the
//! zone needs, Mealie's refusals and look-alikes give no photo and say why, and a photo too big
//! for the device's slot is refused. Mealie is a local socket that answers with what it is given.

use std::sync::{Arc, Mutex};

use addon::actions::{Actions, Running};
use addon::photo::{self, MealieUrl, Refused, ZONE};
use protocol::cooking::{PHOTO_MESSAGE_MAX, RecipeId};
use protocol::{Act, ActResult, Action, Read, ToDevice, decode};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const SOUP: &str = "00000000-0000-4000-8000-000000000001";
const SOUP_ID: RecipeId = RecipeId([0, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, 1]);

/// A 120 x 60 picture of a white strip over a ramp from black to white, with a red patch and a
/// blue patch.
fn picture() -> Vec<u8> {
    std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/picture.webp"
    ))
    .unwrap()
}

/// A WebP of `w` x `h` pixels of noise: what no compression can shrink.
fn noise(w: u32, h: u32) -> Vec<u8> {
    let mut state = 0x2545_f491_u32;
    let rgb: Vec<u8> = (0..w * h * 3)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 8) as u8
        })
        .collect();
    let mut out = Vec::new();
    image_webp::WebPEncoder::new(&mut out)
        .encode(&rgb, w, h, image_webp::ColorType::Rgb8)
        .unwrap();
    out
}

/// The levels of each row, from the photo's compressed pixels.
fn levels(prepared: &photo::Prepared) -> Vec<Vec<u8>> {
    let packed = miniz_oxide::inflate::decompress_to_vec_zlib(&prepared.pixels).unwrap();
    assert_eq!(packed.len(), prepared.packed);
    let width = usize::from(prepared.width);
    packed
        .chunks(width.div_ceil(2))
        .map(|row| {
            row.iter()
                .flat_map(|b| [b >> 4, b & 15])
                .take(width)
                .collect()
        })
        .collect()
}

fn http(status: &str, headers: &str, body: &[u8]) -> Vec<u8> {
    let head = format!(
        "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\n\r\n",
        body.len()
    );
    [head.as_bytes(), body].concat()
}

/// A Mealie that answers every request with `reply` and keeps the request heads it saw.
struct Fake {
    url: MealieUrl,
    seen: Arc<Mutex<Vec<String>>>,
}

async fn mealie(base: &str, reply: Vec<u8>) -> Fake {
    serve(base, reply, false).await
}

/// As [`mealie`], but the connection stays open after the reply, as a keep-alive server's does.
async fn mealie_keeping_open(reply: Vec<u8>) -> Fake {
    serve("", reply, true).await
}

async fn serve(base: &str, reply: Vec<u8>, keep_open: bool) -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let (reply, kept) = (reply.clone(), kept.clone());
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut buf = [0; 1024];
                while !head.ends_with(b"\r\n\r\n") {
                    let n = socket.read(&mut buf).await.unwrap();
                    if n == 0 {
                        return;
                    }
                    head.extend(&buf[..n]);
                }
                kept.lock().unwrap().push(String::from_utf8(head).unwrap());
                socket.write_all(&reply).await.unwrap();
                if keep_open {
                    // Until the client goes.
                    while socket.read(&mut buf).await.is_ok_and(|n| n > 0) {}
                }
            });
        }
    });
    let url = MealieUrl::parse(&format!("http://127.0.0.1:{port}{base}")).unwrap();
    Fake { url, seen }
}

/// Asks for the photo with the `held` rev: the answer, and the messages sent before it.
async fn ask(url: &MealieUrl, held: u32) -> (ActResult, Vec<Vec<u8>>) {
    let actions = photo::reads(Actions::new(false), url.clone());
    let mut running = Running::new(&actions, "inkdash-a1b2c3");
    let act = Act {
        seq: 1,
        action: Action::Photo {
            id: SOUP_ID,
            rev: held,
        },
    };
    assert!(running.start(act).is_none());
    let acted = running.next().await;
    (acted.result, running.queued())
}

#[test]
fn a_known_picture_gives_known_bytes() {
    let prepared = photo::prepare(&picture(), ZONE).unwrap();
    assert_eq!((prepared.width, prepared.height), (404, 304));
    // 202 bytes a row of 404 pixels, 304 rows.
    assert_eq!(prepared.packed, 202 * 304);
    assert_eq!(
        prepared.rev, 1_248_847_341,
        "pinned: the hash of the packed rows"
    );
    // A flat picture compresses well.
    assert_eq!(prepared.pixels.len(), 592);
    assert_eq!(prepared.pixels[..2], [0x78, 0x9c]);
}

#[test]
fn the_picture_is_cropped_to_the_zone_and_each_grey_lands_on_its_level() {
    let rows = levels(&photo::prepare(&picture(), ZONE).unwrap());
    assert_eq!((rows.len(), rows[0].len()), (304, 404));
    // The white strip across the top is paper, in every column.
    assert!(rows[5].iter().all(|l| *l == 15), "{:?}", rows[5]);
    // Below it the ramp climbs from the left edge of the crop to the right.
    let mean = |from: usize, to: usize| {
        let row = &rows[250][from..to];
        row.iter().map(|l| usize::from(*l)).sum::<usize>() as f32 / row.len() as f32
    };
    assert!(mean(0, 40) < mean(180, 220) && mean(180, 220) < mean(360, 404));
    // The crop is the middle 79 columns of 120: a red patch shows its right half at the left
    // edge, a blue one its left half at the right edge, each as the grey of its colour.
    let patch = |rows: &[Vec<u8>], x0: usize, x1: usize| {
        let all: Vec<u8> = rows[110..190]
            .iter()
            .flat_map(|r| r[x0..x1].to_vec())
            .collect();
        all.iter().map(|l| usize::from(*l)).sum::<usize>() as f32 / all.len() as f32
    };
    let red = patch(&rows, 0, 40);
    let blue = patch(&rows, 365, 400);
    assert!((4.0..5.5).contains(&red), "red patch {red}");
    assert!((1.0..2.5).contains(&blue), "blue patch {blue}");
}

#[test]
fn the_message_decodes_to_the_zone_the_pixels_and_their_rev() {
    let prepared = photo::prepare(&picture(), ZONE).unwrap();
    let frame = prepared.message(SOUP_ID).unwrap();
    assert!(frame.len() <= PHOTO_MESSAGE_MAX);
    let Ok(Read::Message(ToDevice::Photo(sent))) = decode::<ToDevice>(&frame) else {
        panic!("not a photo")
    };
    assert_eq!(
        (sent.id, sent.rev, sent.width, sent.height),
        (SOUP_ID, prepared.rev, 404, 304)
    );
    assert_eq!(sent.pixels, prepared.pixels);
}

#[test]
fn a_photo_too_big_for_the_slot_is_refused() {
    // A zone far bigger than the recipe page's, of noise, so that it does not compress.
    let prepared = photo::prepare(&noise(600, 400), (600, 400)).unwrap();
    assert!(prepared.pixels.len() > PHOTO_MESSAGE_MAX);
    assert!(matches!(
        prepared.message(SOUP_ID),
        Err(Refused::TooLarge { .. })
    ));
}

#[tokio::test]
async fn a_picture_fetched_from_mealie_is_sent_before_done() {
    let fake = mealie(
        "/mealie/",
        http("200 OK", "Content-Type: image/webp\r\n", &picture()),
    )
    .await;
    let (result, sent) = ask(&fake.url, 0).await;
    assert_eq!(result, ActResult::Done);
    let [frame] = &sent[..] else {
        panic!("{} messages", sent.len())
    };
    let prepared = photo::prepare(&picture(), ZONE).unwrap();
    assert_eq!(*frame, prepared.message(SOUP_ID).unwrap());
    let seen = fake.seen.lock().unwrap();
    let head = &seen[0];
    assert!(
        head.starts_with(&format!(
            "GET /mealie/api/media/recipes/{SOUP}/images/original.webp HTTP/1.1\r\n"
        )),
        "{head}"
    );
    assert!(
        head.contains(&format!("Host: {}\r\n", fake.url.host_port())),
        "{head}"
    );
}

#[tokio::test]
async fn a_held_rev_that_matches_answers_done_with_no_bulk_and_another_one_sends_it() {
    let fake = mealie("", http("200 OK", "", &picture())).await;
    let rev = photo::prepare(&picture(), ZONE).unwrap().rev;
    assert_eq!(ask(&fake.url, rev).await, (ActResult::Done, vec![]));
    let (result, sent) = ask(&fake.url, rev ^ 1).await;
    assert_eq!((result, sent.len()), (ActResult::Done, 1));
}

#[tokio::test]
async fn a_404_gives_no_photo_and_answers_changed() {
    let fake = mealie("", http("404 Not Found", "", b"{\"detail\":\"Not Found\"}")).await;
    assert_eq!(ask(&fake.url, 0).await, (ActResult::Changed, vec![]));
}

#[tokio::test]
async fn answers_that_are_no_picture_give_no_photo() {
    let login = b"<!doctype html><title>Mealie login</title><form></form>";
    let answers = [
        // A login page served as if it were the picture.
        http("200 OK", "Content-Type: text/html\r\n", login),
        // A picture cut short.
        http("200 OK", "", &picture()[..100]),
        // A redirect to a login, and a server's error.
        http("302 Found", "Location: /login\r\n", b""),
        http("500 Internal Server Error", "", b"boom"),
        // Forms of body this client does not read.
        http("200 OK", "Transfer-Encoding: chunked\r\n", &picture()),
        http("200 OK", "Content-Encoding: gzip\r\n", &picture()),
        b"not http at all".to_vec(),
    ];
    for answer in answers {
        let shown = String::from_utf8_lossy(&answer[..40.min(answer.len())]).into_owned();
        let fake = mealie("", answer).await;
        assert_eq!(
            ask(&fake.url, 0).await,
            (ActResult::Home, vec![]),
            "{shown}"
        );
    }
}

#[tokio::test]
async fn a_mealie_that_is_not_there_gives_no_photo() {
    let url = {
        let free = TcpListener::bind("127.0.0.1:0").await.unwrap();
        MealieUrl::parse(&format!(
            "http://127.0.0.1:{}",
            free.local_addr().unwrap().port()
        ))
        .unwrap()
    };
    assert_eq!(ask(&url, 0).await, (ActResult::Home, vec![]));
}

#[tokio::test]
async fn a_body_is_read_to_its_length_and_not_to_the_end_of_the_connection() {
    let fake = mealie_keeping_open(http("200 OK", "", &picture())).await;
    let asked = tokio::time::timeout(std::time::Duration::from_secs(10), ask(&fake.url, 0)).await;
    let (result, sent) = asked.expect("the read waited for the connection to close");
    assert_eq!((result, sent.len()), (ActResult::Done, 1));
}

#[tokio::test]
async fn a_body_shorter_than_its_length_gives_no_photo() {
    let mut reply = http("200 OK", "", &picture());
    reply.truncate(reply.len() - 10);
    let fake = mealie("", reply).await;
    assert_eq!(ask(&fake.url, 0).await, (ActResult::Home, vec![]));
}

#[test]
fn no_photo_has_rev_0() {
    assert_ne!(photo::prepare(&picture(), ZONE).unwrap().rev, 0);
}

#[test]
fn a_cancelled_preparation_stops_before_its_first_step() {
    let live = std::sync::atomic::AtomicBool::new(false);
    assert!(matches!(
        photo::prepare_while(&picture(), ZONE, &live),
        Err(Refused::Cancelled)
    ));
}

#[tokio::test]
async fn a_dropped_read_gives_its_decode_back() {
    // Large enough to be decoding for a while.
    let big = noise(2500, 2000);
    let fake = mealie("", http("200 OK", "", &big)).await;
    assert_eq!(photo::decodes_free(), photo::DECODES_MAX);
    let actions = photo::reads(Actions::new(false), fake.url.clone());
    let mut running = Running::new(&actions, "inkdash-a1b2c3");
    let action = Action::Photo {
        id: SOUP_ID,
        rev: 0,
    };
    assert!(running.start(Act { seq: 1, action }).is_none());
    while photo::decodes_free() == photo::DECODES_MAX {
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
    drop(running);
    for _ in 0..2000 {
        if photo::decodes_free() == photo::DECODES_MAX {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    panic!("the decode still holds its place");
}
