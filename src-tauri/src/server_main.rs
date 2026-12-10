mod models;
mod protocol;

use models::Track;
use protocol::dell_dj::DjManager;
use protocol::driver_detector::DriverDetector;
use protocol::simulator::SIMULATOR;
use std::io::Read;
use std::path::{Path, PathBuf};
use tiny_http::{Header, Response, Server, StatusCode};

fn generate_udev_rules() -> String {
    r#"# Dell Digital Jukebox (1st Generation 15GB & 20GB)
# Place in: /etc/udev/rules.d/60-dell-dj.rules
# Reload with: sudo udevadm control --reload-rules && sudo udevadm trigger

# Dell DJ 1st Gen (15GB/20GB) & Pocket DJ
SUBSYSTEM=="usb", ATTR{idVendor}=="413c", ATTR{idProduct}=="4500", MODE="0666", GROUP="plugdev"
SUBSYSTEM=="usb", ATTR{idVendor}=="413c", ATTR{idProduct}=="4501", MODE="0666", GROUP="plugdev"

# Creative OEM Fallback (Zen NX / Xtra)
SUBSYSTEM=="usb", ATTR{idVendor}=="041e", ATTR{idProduct}=="4111", MODE="0666", GROUP="plugdev"
"#
    .to_string()
}

fn json_response<T: serde::Serialize>(data: &T) -> Response<std::io::Cursor<Vec<u8>>> {
    let json = serde_json::to_vec(data).unwrap_or_default();
    let header = Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap();
    let cors = Header::from_bytes(&b"Access-Control-Allow-Origin"[..], &b"*"[..]).unwrap();
    let cors_methods = Header::from_bytes(
        &b"Access-Control-Allow-Methods"[..],
        &b"GET, POST, DELETE, OPTIONS"[..],
    )
    .unwrap();
    let cors_headers = Header::from_bytes(
        &b"Access-Control-Allow-Headers"[..],
        &b"Content-Type"[..],
    )
    .unwrap();

    let mut res = Response::from_data(json);
    res.add_header(header);
    res.add_header(cors);
    res.add_header(cors_methods);
    res.add_header(cors_headers);
    res
}

fn text_response(text: &str, status: u16) -> Response<std::io::Cursor<Vec<u8>>> {
    let header = Header::from_bytes(&b"Content-Type"[..], &b"text/plain"[..]).unwrap();
    let cors = Header::from_bytes(&b"Access-Control-Allow-Origin"[..], &b"*"[..]).unwrap();
    let mut res = Response::from_data(text.as_bytes().to_vec()).with_status_code(StatusCode(status));
    res.add_header(header);
    res.add_header(cors);
    res
}

fn empty_options_response() -> Response<std::io::Cursor<Vec<u8>>> {
    let cors = Header::from_bytes(&b"Access-Control-Allow-Origin"[..], &b"*"[..]).unwrap();
    let cors_methods = Header::from_bytes(
        &b"Access-Control-Allow-Methods"[..],
        &b"GET, POST, DELETE, OPTIONS"[..],
    )
    .unwrap();
    let cors_headers = Header::from_bytes(
        &b"Access-Control-Allow-Headers"[..],
        &b"Content-Type"[..],
    )
    .unwrap();
    let mut res = Response::from_data(Vec::new()).with_status_code(StatusCode(204));
    res.add_header(cors);
    res.add_header(cors_methods);
    res.add_header(cors_headers);
    res
}

fn get_mime(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css",
        "js" => "application/javascript",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "json" => "application/json",
        _ => "application/octet-stream",
    }
}

fn serve_static(req_url: &str, dist_dir: &Path) -> Option<Response<std::fs::File>> {
    let clean_path = if req_url == "/" {
        "index.html"
    } else {
        req_url.trim_start_matches('/')
    };

    let full_path = dist_dir.join(clean_path);
    if full_path.is_file() {
        if let Ok(file) = std::fs::File::open(&full_path) {
            let mime = get_mime(&full_path);
            let header = Header::from_bytes(&b"Content-Type"[..], mime.as_bytes()).unwrap();
            let mut res = Response::from_file(file);
            res.add_header(header);
            return Some(res);
        }
    }

    // SPA fallback
    let index_path = dist_dir.join("index.html");
    if index_path.is_file() {
        if let Ok(file) = std::fs::File::open(&index_path) {
            let header = Header::from_bytes(&b"Content-Type"[..], &b"text/html; charset=utf-8"[..]).unwrap();
            let mut res = Response::from_file(file);
            res.add_header(header);
            return Some(res);
        }
    }

    None
}

fn main() {
    let port = std::env::var("PORT").unwrap_or_else(|_| "5174".to_string());
    let addr = format!("0.0.0.0:{}", port);
    println!("=======================================================");
    println!("   Dell Digital Jukebox (1st Gen) Modern Manager");
    println!("=======================================================");
    println!("Starting server on http://{}", addr);

    let server = Server::http(&addr).expect("Failed to start HTTP server");
    let dist_dir = PathBuf::from(std::env::var("FRONTEND_DIST").unwrap_or_else(|_| "dist".to_string()));

    println!("Serving static files from: {:?}", dist_dir);
    println!("Web UI is ready! Open http://localhost:{} in your browser", port);

    for mut request in server.incoming_requests() {
        let method = request.method().as_str().to_string();
        let url = request.url().to_string();

        if method == "OPTIONS" {
            let _ = request.respond(empty_options_response());
            continue;
        }

        if url.starts_with("/api/") {
            let path_parts: Vec<&str> = url.trim_start_matches("/api/").split('?').next().unwrap_or("").split('/').collect();

            match (method.as_str(), path_parts.as_slice()) {
                ("GET", ["status"]) => {
                    let status = DjManager::get_status(false);
                    let _ = request.respond(json_response(&status));
                }
                ("GET", ["tracks"]) => {
                    let tracks = DjManager::list_tracks(false);
                    let _ = request.respond(json_response(&tracks));
                }
                ("POST", ["tracks", "upload"]) => {
                    let mut body = String::new();
                    let _ = request.as_reader().read_to_string(&mut body);
                    #[derive(serde::Deserialize)]
                    struct UploadPayload {
                        file_path: Option<String>,
                        title: Option<String>,
                        artist: Option<String>,
                        album: Option<String>,
                        genre: Option<String>,
                    }
                    if let Ok(payload) = serde_json::from_str::<UploadPayload>(&body) {
                        if let Some(file_path) = payload.file_path {
                            match DjManager::upload_track(&file_path, false) {
                                Ok(track) => {
                                    let _ = request.respond(json_response(&track));
                                }
                                Err(err) => {
                                    let _ = request.respond(text_response(&err, 400));
                                }
                            }
                        } else {
                            // Virtual upload with user provided metadata
                            let mut sim = SIMULATOR.lock().unwrap();
                            let new_id = sim.next_track_id();
                            let title = payload.title.unwrap_or_else(|| "Uploaded Song".to_string());
                            let artist = payload.artist.unwrap_or_else(|| "Unknown Artist".to_string());
                            let album = payload.album.unwrap_or_else(|| "Unknown Album".to_string());
                            let genre = payload.genre.unwrap_or_else(|| "Rock".to_string());
                            let track = Track {
                                id: new_id,
                                title,
                                artist,
                                album,
                                genre,
                                year: 2004,
                                track_nr: 1,
                                length_sec: 215,
                                bitrate_kbps: 192,
                                filesize_bytes: 5_200_000,
                                filename: "uploaded_track.mp3".to_string(),
                                codec: "MP3".to_string(),
                            };
                            sim.add_track(track.clone());
                            let _ = request.respond(json_response(&track));
                        }
                    } else {
                        let _ = request.respond(text_response("Invalid JSON payload", 400));
                    }
                }
                ("DELETE", ["tracks", id_str]) => {
                    if let Ok(id) = id_str.parse::<u32>() {
                        match DjManager::delete_track(id, false) {
                            Ok(_) => {
                                let _ = request.respond(json_response(&serde_json::json!({"success": true})));
                            }
                            Err(e) => {
                                let _ = request.respond(text_response(&e, 404));
                            }
                        }
                    } else {
                        let _ = request.respond(text_response("Invalid track ID", 400));
                    }
                }
                ("GET", ["playlists"]) => {
                    let playlists = DjManager::list_playlists(false);
                    let _ = request.respond(json_response(&playlists));
                }
                ("POST", ["playlists"]) => {
                    let mut body = String::new();
                    let _ = request.as_reader().read_to_string(&mut body);
                    #[derive(serde::Deserialize)]
                    struct PlPayload {
                        name: String,
                        track_ids: Vec<u32>,
                    }
                    if let Ok(p) = serde_json::from_str::<PlPayload>(&body) {
                        let res = DjManager::create_playlist(&p.name, &p.track_ids, false);
                        let _ = request.respond(json_response(&res));
                    } else {
                        let _ = request.respond(text_response("Invalid playlist payload", 400));
                    }
                }
                ("DELETE", ["playlists", id_str]) => {
                    if let Ok(id) = id_str.parse::<u32>() {
                        let _ = DjManager::delete_playlist(id, false);
                        let _ = request.respond(json_response(&serde_json::json!({"success": true})));
                    } else {
                        let _ = request.respond(text_response("Invalid playlist ID", 400));
                    }
                }
                ("POST", ["owner"]) => {
                    let mut body = String::new();
                    let _ = request.as_reader().read_to_string(&mut body);
                    #[derive(serde::Deserialize)]
                    struct OwnerPayload {
                        owner_name: String,
                    }
                    if let Ok(p) = serde_json::from_str::<OwnerPayload>(&body) {
                        let _ = DjManager::set_owner_name(&p.owner_name, false);
                        let _ = request.respond(json_response(&serde_json::json!({"success": true, "owner": p.owner_name})));
                    } else {
                        let _ = request.respond(text_response("Invalid payload", 400));
                    }
                }
                ("GET", ["lcd"]) => {
                    let lcd = DjManager::get_lcd_state();
                    let _ = request.respond(json_response(&lcd));
                }
                ("POST", ["lcd", "control"]) => {
                    let mut body = String::new();
                    let _ = request.as_reader().read_to_string(&mut body);
                    #[derive(serde::Deserialize)]
                    struct LcdControlPayload {
                        action: String,
                        param: Option<String>,
                    }
                    if let Ok(p) = serde_json::from_str::<LcdControlPayload>(&body) {
                        let state = DjManager::update_lcd_state(&p.action, p.param);
                        let _ = request.respond(json_response(&state));
                    } else {
                        let _ = request.respond(text_response("Invalid LCD control payload", 400));
                    }
                }
                ("GET", ["driver", "status"]) => {
                    let status = DriverDetector::check_status();
                    let _ = request.respond(json_response(&status));
                }
                ("POST", ["driver", "install"]) => {
                    match DriverDetector::install_driver() {
                        Ok(msg) => {
                            let _ = request.respond(json_response(&serde_json::json!({"success": true, "message": msg})));
                        }
                        Err(err) => {
                            let _ = request.respond(text_response(&err, 500));
                        }
                    }
                }
                ("GET", ["udev"]) => {
                    let rules = generate_udev_rules();
                    let _ = request.respond(text_response(&rules, 200));
                }
                _ => {
                    let _ = request.respond(text_response("API endpoint not found", 404));
                }
            }
        } else {
            // Serve static files
            if let Some(res) = serve_static(&url, &dist_dir) {
                let _ = request.respond(res);
            } else {
                let _ = request.respond(text_response("Not Found", 404));
            }
        }
    }
}
