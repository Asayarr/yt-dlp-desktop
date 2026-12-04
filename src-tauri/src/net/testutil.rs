//! 测试用的极简 HTTP/1.1 服务器：可模拟 200/206(Range)/404/半截断流/卡死 等情况。

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Clone)]
pub enum Route {
    /// 正常返回；支持 HEAD 与 `Range: bytes=N-`
    Body(Vec<u8>),
    Status(u16),
    /// 声明 `declared` 字节，只发送 `sent` 后断开
    Truncated { declared: usize, sent: Vec<u8> },
    /// 声明 `declared` 字节，发送 `sent` 后挂起不动
    Stall { declared: usize, sent: Vec<u8> },
}

pub struct TestServer {
    pub addr: SocketAddr,
    hits: Arc<Mutex<HashMap<String, usize>>>,
}

impl TestServer {
    pub async fn start(routes: Vec<(&str, Route)>) -> TestServer {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let routes: Arc<HashMap<String, Route>> =
            Arc::new(routes.into_iter().map(|(p, r)| (p.to_string(), r)).collect());
        let hits: Arc<Mutex<HashMap<String, usize>>> = Arc::default();
        let hits2 = hits.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let routes = routes.clone();
                let hits = hits2.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 1024];
                    loop {
                        match sock.read(&mut tmp).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => {
                                buf.extend_from_slice(&tmp[..n]);
                                if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                                    break;
                                }
                            }
                        }
                    }
                    let req = String::from_utf8_lossy(&buf).to_string();
                    let mut lines = req.lines();
                    let first = lines.next().unwrap_or("");
                    let mut parts = first.split_whitespace();
                    let method = parts.next().unwrap_or("GET").to_string();
                    let path = parts.next().unwrap_or("/").to_string();
                    let range_start: Option<usize> = lines.find_map(|l| {
                        let l = l.to_ascii_lowercase();
                        l.strip_prefix("range: bytes=").and_then(|v| v.split('-').next().and_then(|n| n.parse().ok()))
                    });
                    *hits.lock().unwrap().entry(path.clone()).or_default() += 1;

                    let route = routes.get(&path).cloned().unwrap_or(Route::Status(404));
                    match route {
                        Route::Status(code) => {
                            let _ = sock
                                .write_all(format!("HTTP/1.1 {code} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes())
                                .await;
                        }
                        Route::Body(body) => {
                            let (status, slice, extra) = match range_start {
                                Some(s) if s < body.len() => (
                                    "206 Partial Content",
                                    &body[s..],
                                    format!("Content-Range: bytes {}-{}/{}\r\n", s, body.len() - 1, body.len()),
                                ),
                                _ => ("200 OK", &body[..], String::new()),
                            };
                            let head = format!(
                                "HTTP/1.1 {status}\r\nContent-Length: {}\r\n{extra}Accept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                                slice.len()
                            );
                            let _ = sock.write_all(head.as_bytes()).await;
                            if method != "HEAD" {
                                let _ = sock.write_all(slice).await;
                            }
                        }
                        Route::Truncated { declared, sent } => {
                            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {declared}\r\nConnection: close\r\n\r\n");
                            let _ = sock.write_all(head.as_bytes()).await;
                            let _ = sock.write_all(&sent).await;
                        }
                        Route::Stall { declared, sent } => {
                            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {declared}\r\nConnection: close\r\n\r\n");
                            let _ = sock.write_all(head.as_bytes()).await;
                            let _ = sock.write_all(&sent).await;
                            let _ = sock.flush().await;
                            tokio::time::sleep(Duration::from_secs(60)).await;
                        }
                    }
                    let _ = sock.shutdown().await;
                });
            }
        });
        TestServer { addr, hits }
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.addr, path)
    }

    pub fn hits(&self, path: &str) -> usize {
        *self.hits.lock().unwrap().get(path).unwrap_or(&0)
    }
}
