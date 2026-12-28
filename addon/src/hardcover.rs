//! The user's books from Hardcover: the ones they have read and rated, each with its cover.

use std::time::Duration;

use protocol::Secret;
use serde_json::Value;

use crate::https::{self, Request};

const URL: &str = "https://api.hardcover.app/v1/graphql";
/// Status 3 is Read. One top-level field: one request of the day's allowance.
const QUERY: &str = r#"{"query":"{ me { user_books(where: {status_id: {_eq: 3}, rating: {_is_null: false}}) { rating last_read_date book { title image { url } } } } }"}"#;
/// A library of some thousand books is well under this.
const ANSWER_MAX: u64 = 4 * 1024 * 1024;
/// Hardcover ends a query at 30 seconds.
const TIMEOUT: Duration = Duration::from_secs(40);

#[derive(Debug, PartialEq, Eq)]
pub struct Book {
    pub title: String,
    /// The cover's address.
    pub cover: String,
    /// The rating in half stars, 1 to 10.
    pub half_stars: u8,
    /// The year it was last finished, when Hardcover has the date.
    pub year: Option<i16>,
}

/// The books of the token's user, asked of Hardcover. Blocks.
pub fn books(token: &Secret) -> Result<Vec<Book>, String> {
    // The site shows a token with `Bearer ` before it, and it is pasted either way.
    let bare = token.expose().trim();
    let token = Secret::new(bare.strip_prefix("Bearer ").unwrap_or(bare).trim());
    let request = Request {
        url: URL,
        bearer: Some(&token),
        json: Some(QUERY),
        limit: ANSWER_MAX,
        timeout: TIMEOUT,
    };
    let body = https::fetch(&request).map_err(|e| e.to_string())?;
    read(&body)
}

/// Asks for the books and logs one of them, picked at random; its title only at debug.
pub fn log_pick(token: &Secret) {
    match books(token) {
        Ok(books) if books.is_empty() => log::warn!("hardcover: no rated book with a cover"),
        Ok(books) => {
            let book = &books[any(books.len())];
            log::info!(
                "hardcover: {} rated books; picked one of {} half stars, read in {:?}",
                books.len(),
                book.half_stars,
                book.year
            );
            log::debug!("hardcover: picked {:?}, cover {}", book.title, book.cover);
        }
        Err(why) => log::warn!("hardcover: no books: {why}"),
    }
}

/// One of `count`, at random: std seeds each hasher anew.
fn any(count: usize) -> usize {
    use std::hash::{BuildHasher, Hasher};
    let random = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    (random % count as u64) as usize
}

/// The books in Hardcover's answer; one with no cover or no rating is left out.
pub fn read(body: &[u8]) -> Result<Vec<Book>, String> {
    let json: Value =
        serde_json::from_slice(body).map_err(|_| "the answer is not JSON".to_string())?;
    let Some(rows) = json
        .pointer("/data/me/0/user_books")
        .and_then(Value::as_array)
    else {
        // The answer's own words say why, and hold nothing of the request.
        let why = json
            .pointer("/errors/0/message")
            .or_else(|| json.get("error"))
            .and_then(Value::as_str)
            .unwrap_or("the answer has no books");
        return Err(why.chars().take(120).collect());
    };
    Ok(rows.iter().filter_map(book).collect())
}

fn book(row: &Value) -> Option<Book> {
    // A numeric column arrives as a number or as its text.
    let rating = match row.get("rating")? {
        Value::String(text) => text.parse().ok()?,
        other => other.as_f64()?,
    };
    let half_stars = (rating * 2.0).round();
    let year = row
        .get("last_read_date")
        .and_then(Value::as_str)
        .and_then(|date| date.get(..4)?.parse().ok());
    Some(Book {
        title: row.pointer("/book/title")?.as_str()?.to_string(),
        cover: row.pointer("/book/image/url")?.as_str()?.to_string(),
        half_stars: (1.0..=10.0)
            .contains(&half_stars)
            .then_some(half_stars as u8)?,
        year,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rated_books_with_a_cover_are_read_and_a_refusal_says_why() {
        let body = br#"{"data":{"me":[{"user_books":[
            {"rating":4.5,"last_read_date":"2026-12-12",
             "book":{"title":"Dune","image":{"url":"https://example.org/dune.jpg"}}},
            {"rating":"3.0","last_read_date":null,
             "book":{"title":"Emma","image":{"url":"https://example.org/emma.jpg"}}},
            {"rating":5,"last_read_date":"2020-01-01","book":{"title":"No cover","image":null}},
            {"rating":0,"last_read_date":"2020-01-01",
             "book":{"title":"Unrated","image":{"url":"https://example.org/u.jpg"}}}
        ]}]}}"#;
        let book = |title: &str, cover: &str, half_stars, year| Book {
            title: title.into(),
            cover: cover.into(),
            half_stars,
            year,
        };
        assert_eq!(
            read(body).unwrap(),
            [
                book("Dune", "https://example.org/dune.jpg", 9, Some(2026)),
                book("Emma", "https://example.org/emma.jpg", 6, None),
            ]
        );
        let refused = br#"{"error":"invalid_token","error_description":"expired"}"#;
        assert_eq!(read(refused).unwrap_err(), "invalid_token");
        assert_eq!(read(b"<html>").unwrap_err(), "the answer is not JSON");
    }
}
