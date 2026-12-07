//! City search through the Open-Meteo geocoding API, fetched with `curl`. Shared by both settings
//! windows (GTK on Linux, the Tauri app on Windows and macOS).

use serde::{Deserialize, Serialize};
use std::process::Command;

const ENDPOINT: &str = "https://geocoding-api.open-meteo.com/v1/search";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Place {
    /// For example "Paris, Île-de-France Region, France".
    pub label: String,
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Deserialize)]
struct Response {
    // The API leaves the key out when nothing matches.
    #[serde(default)]
    results: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    name: String,
    latitude: f64,
    longitude: f64,
    admin1: Option<String>,
    country: Option<String>,
}

fn parse(json: &[u8]) -> Result<Vec<Place>, String> {
    let response: Response = serde_json::from_slice(json)
        .map_err(|e| format!("unexpected reply from the search: {e}"))?;
    Ok(response
        .results
        .into_iter()
        .map(|item| {
            let label = [Some(item.name), item.admin1, item.country]
                .into_iter()
                .flatten()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(", ");
            Place {
                label,
                latitude: item.latitude,
                longitude: item.longitude,
            }
        })
        .collect())
}

/// Looks the text up and returns up to five matches. Only the typed text is sent.
pub fn search(query: &str) -> Result<Vec<Place>, String> {
    let output = Command::new("curl")
        .args(["--silent", "--show-error", "--fail", "--max-time", "10"])
        .args(["--proto", "=https", "--get"])
        .arg("--data-urlencode")
        .arg(format!("name={query}"))
        .args([
            "--data",
            "count=5",
            "--data",
            "language=en",
            "--data",
            "format=json",
        ])
        .arg(ENDPOINT)
        .output()
        .map_err(|e| format!("cannot run curl, is it installed? ({e})"))?;
    if !output.status.success() {
        let reason = String::from_utf8_lossy(&output.stderr);
        return Err(format!("the search failed: {}", reason.trim()));
    }
    parse(&output.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_matches_into_labelled_places() {
        let json = br#"{"results":[
            {"id":1,"name":"Springfield","latitude":39.80,"longitude":-89.64,"admin1":"Illinois","country":"United States"},
            {"id":2,"name":"Springfield","latitude":37.21,"longitude":-93.29,"country":"United States"},
            {"id":3,"name":"Nowhere","latitude":1.5,"longitude":2.5}
        ],"generationtime_ms":0.2}"#;
        let places = parse(json).unwrap();
        assert_eq!(places.len(), 3);
        assert_eq!(places[0].label, "Springfield, Illinois, United States");
        assert_eq!(places[0].latitude, 39.80);
        assert_eq!(places[0].longitude, -89.64);
        assert_eq!(places[1].label, "Springfield, United States");
        assert_eq!(places[2].label, "Nowhere");
    }

    #[test]
    fn no_matches_is_an_empty_list() {
        assert_eq!(parse(br#"{"generationtime_ms":0.1}"#).unwrap(), vec![]);
    }

    #[test]
    fn garbage_is_an_error() {
        assert!(parse(b"<html>nope</html>").is_err());
    }
}
