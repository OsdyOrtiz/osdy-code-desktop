//! One visible Chromium window for the manual tab, with CDP over private pipes.

mod pipes;
#[cfg(windows)]
pub(crate) use pipes::{BROKER_FLAG, run_broker};

use std::{
    collections::HashMap,
    io::{self, Read, Write},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use async_channel::{Receiver, Sender};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gentle_core::{
    manual_browser::{self, VIEWPORT},
    web_browsers::WebBrowser,
};
use serde_json::{Value, json};

use crate::shared::i18n::Message;

pub(in crate::features) const CLOSED: &str =
    "The external manual browser or its page was closed. Use Generate manual to reopen it.";
pub(super) const NOT_INSTALLED: &str =
    "To generate a manual, install Google Chrome, Microsoft Edge, Brave or Chromium.";
const TIMEOUT: &str = "The external manual browser did not respond in time.";
const ATTACH_FAILED: &str = "Could not attach to the manual browser page.";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
static PROFILE_IN_USE: AtomicBool = AtomicBool::new(false);
static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);

type Reply = Result<Value, String>;

#[derive(Default)]
struct State {
    disconnected: bool,
    target: Option<(String, String)>,
    target_closed: bool,
    main_frame: Option<String>,
    pending: HashMap<u64, Sender<Reply>>,
    /// Every request asked for, as `<method> <params>`.
    #[cfg(test)]
    sent: Vec<String>,
}

struct Wire {
    state: Arc<Mutex<State>>,
    writes: Sender<Vec<u8>>,
    navigation: Sender<String>,
    next: AtomicU64,
}

impl Wire {
    fn new(
        mut read: impl Read + Send + 'static,
        mut write: impl Write + Send + 'static,
        navigation: Sender<String>,
    ) -> Arc<Self> {
        let state = Arc::new(Mutex::new(State::default()));
        let (writes, queue) = async_channel::unbounded::<Vec<u8>>();
        let reader = state.clone();
        let stop_writes = writes.clone();
        let reader_navigation = navigation.clone();
        let writer_navigation = navigation.clone();
        std::thread::spawn(move || {
            let mut pending = Vec::new();
            let mut buf = [0; 65536];
            loop {
                let count = match read.read(&mut buf) {
                    Ok(0) => break,
                    Ok(count) => count,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                };
                for frame in manual_browser::frames(&mut pending, &buf[..count]) {
                    let Ok(message) = serde_json::from_slice::<Value>(&frame) else {
                        continue;
                    };
                    receive(&mut reader.lock().unwrap(), message, &reader_navigation);
                }
            }
            disconnect(&reader);
            reader_navigation.close();
            stop_writes.close();
        });
        let writer = state.clone();
        std::thread::spawn(move || {
            while let Ok(bytes) = queue.recv_blocking() {
                if write.write_all(&bytes).is_err() {
                    disconnect(&writer);
                    writer_navigation.close();
                    queue.close();
                    break;
                }
            }
        });
        Arc::new(Self {
            state,
            writes,
            navigation,
            next: AtomicU64::new(1),
        })
    }

    async fn request(
        &self,
        method: &str,
        params: Value,
        session: Option<&str>,
        timeout: Duration,
    ) -> Reply {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = async_channel::bounded(1);
        {
            let mut state = self.state.lock().unwrap();
            #[cfg(test)]
            state.sent.push(format!("{method} {params}"));
            if state.disconnected || session.is_some() && state.target_closed {
                return Err(CLOSED.into());
            }
            state.pending.insert(id, tx);
        }
        // Removing the pending entry on cancellation also handles a caller
        // that was dropped while awaiting a response.
        let _pending = Pending {
            state: &self.state,
            id,
        };
        self.writes
            .try_send(manual_browser::encode(id, method, params, session))
            .map_err(|_| CLOSED.to_owned())?;
        smol::future::or(
            async { rx.recv().await.unwrap_or_else(|_| Err(CLOSED.into())) },
            async {
                smol::Timer::after(timeout).await;
                Err(TIMEOUT.into())
            },
        )
        .await
    }

    fn close(&self) {
        self.state.lock().unwrap().target_closed = true;
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let _ = self
            .writes
            .try_send(manual_browser::encode(id, "Browser.close", json!({}), None));
        self.writes.close();
        disconnect(&self.state);
        self.navigation.close();
    }
}

struct Pending<'a> {
    state: &'a Mutex<State>,
    id: u64,
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        self.state.lock().unwrap().pending.remove(&self.id);
    }
}

fn disconnect(state: &Mutex<State>) {
    let mut state = state.lock().unwrap();
    state.disconnected = true;
    state.pending.clear();
}

fn receive(state: &mut State, mut message: Value, navigation: &Sender<String>) {
    if let Some(id) = message["id"].as_u64() {
        if let Some(reply) = state.pending.remove(&id) {
            let result = if state.target_closed || state.disconnected {
                Err(CLOSED.into())
            } else if let Some(error) = message["error"]["message"].as_str() {
                Err(error.into())
            } else {
                Ok(message["result"].take())
            };
            let _ = reply.try_send(result);
        }
        return;
    }
    let Some((target, session)) = &state.target else {
        return;
    };
    let method = message["method"].as_str();
    let params = &message["params"];
    let attached = message["sessionId"].as_str() == Some(session);
    if (method == Some("Target.detachedFromTarget")
        && params["sessionId"].as_str() == Some(session))
        || (method == Some("Target.targetDestroyed") && params["targetId"].as_str() == Some(target))
        || (attached && method == Some("Inspector.detached"))
    {
        state.target_closed = true;
        state.pending.clear();
        navigation.close();
    } else if attached {
        let url = match method {
            Some("Page.frameNavigated") if params["frame"].get("parentId").is_none() => {
                state.main_frame = params["frame"]["id"].as_str().map(str::to_owned);
                params["frame"]["url"].as_str()
            }
            Some("Page.navigatedWithinDocument")
                if params["frameId"].as_str() == state.main_frame.as_deref() =>
            {
                params["url"].as_str()
            }
            _ => None,
        };
        if let Some(url) = url.filter(|url| super::tab::allowed_address(url)) {
            let _ = navigation.force_send(url.into());
        }
    }
}

struct Profile;

impl Profile {
    fn acquire() -> Result<Self, Message> {
        PROFILE_IN_USE
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| Self)
            .map_err(|_| {
                Message::new(
                    "The manual browser is already in use. Close the other manual browser first.",
                )
            })
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        PROFILE_IN_USE.store(false, Ordering::Release);
    }
}

pub(super) struct Chrome {
    pub page: Page,
    /// The page's address when attached (the requested one if Chrome
    /// reported none the app shows).
    pub url: String,
    stopped: Option<Receiver<()>>,
}

pub(super) async fn start(
    chosen: Option<&'static WebBrowser>,
    url: &str,
    navigation: Sender<String>,
) -> Result<Chrome, Message> {
    let program = crate::platform::browsers::locate_manual(chosen)
        .ok_or_else(|| Message::new(NOT_INSTALLED))?;
    let profile = crate::shared::data_dir::app()
        .ok_or_else(|| {
            Message::new("Could not find the app data directory for the manual browser.")
        })?
        .join("manual-browser");
    Chrome::launch(
        &program,
        &profile,
        url,
        navigation,
        #[cfg(windows)]
        &std::env::current_exe().map_err(launch_error)?,
    )
    .await
}

fn launch_error(error: io::Error) -> Message {
    Message::with_error(
        "Could not launch the external manual browser: {error}",
        error,
    )
}

impl Chrome {
    #[cfg(test)]
    pub(super) fn test_browser(navigation: Sender<String>, url: &str) -> Self {
        Self {
            page: Page {
                wire: Arc::new(Wire {
                    state: Arc::default(),
                    writes: async_channel::unbounded().0,
                    navigation,
                    next: AtomicU64::new(1),
                }),
                identity: NEXT_SESSION.fetch_add(1, Ordering::Relaxed),
                session: String::new(),
            },
            url: url.to_owned(),
            stopped: None,
        }
    }

    async fn launch(
        program: &Path,
        profile_dir: &Path,
        url: &str,
        navigation: Sender<String>,
        #[cfg(windows)] broker_program: &Path,
    ) -> Result<Self, Message> {
        let profile = Profile::acquire()?;
        let (mut child, read, write) = pipes::spawn(
            program,
            profile_dir,
            url,
            #[cfg(windows)]
            broker_program,
        )
        .map_err(launch_error)?;
        let wire = Wire::new(read, write, navigation);
        let watcher = wire.clone();
        let (done, stopped) = async_channel::bounded(1);
        std::thread::spawn(move || {
            // EOF, a failed write and a detached target all close navigation.
            // Check the process too, in case a descendant still holds a pipe.
            let exited = smol::block_on(async {
                loop {
                    match child.try_wait() {
                        Ok(Some(_)) => break true,
                        Ok(None) => {}
                        Err(_) => break false,
                    }
                    if smol::future::or(
                        async {
                            watcher.navigation.closed().await;
                            true
                        },
                        async {
                            smol::Timer::after(Duration::from_millis(100)).await;
                            false
                        },
                    )
                    .await
                    {
                        break false;
                    }
                }
            });
            watcher.close();
            if !exited {
                // Closing the write queue drops the pipe when the writer finishes.
                // Give the Windows broker time to handle EOF and reap its browser.
                #[cfg(windows)]
                let grace = Duration::from_secs(4);
                #[cfg(not(windows))]
                let grace = Duration::from_secs(2);
                let until = Instant::now() + grace;
                loop {
                    match child.try_wait() {
                        Ok(Some(_)) => break,
                        Ok(None) if Instant::now() < until => {
                            std::thread::sleep(Duration::from_millis(25));
                        }
                        Ok(None) => {
                            let _ = child.kill();
                            let _ = child.wait();
                            break;
                        }
                        Err(_) => break,
                    }
                }
            }
            drop(profile);
            let _ = done.try_send(());
        });
        let mut chrome = Self {
            page: Page {
                wire,
                identity: NEXT_SESSION.fetch_add(1, Ordering::Relaxed),
                session: String::new(),
            },
            url: url.to_owned(),
            stopped: Some(stopped),
        };
        chrome
            .attach(url)
            .await
            .map_err(|error| match error.as_str() {
                CLOSED => Message::new(CLOSED),
                TIMEOUT => Message::new(TIMEOUT),
                ATTACH_FAILED => Message::new(ATTACH_FAILED),
                _ => Message::raw(error),
            })?;
        Ok(chrome)
    }

    async fn attach(&mut self, url: &str) -> Result<(), String> {
        let wire = &self.page.wire;
        wire.request(
            "Target.setDiscoverTargets",
            json!({"discover": true}),
            None,
            REQUEST_TIMEOUT,
        )
        .await?;
        let until = Instant::now() + Duration::from_secs(10);
        let target = loop {
            let result = wire
                .request("Target.getTargets", json!({}), None, REQUEST_TIMEOUT)
                .await?;
            if let Some(pages) = result["targetInfos"].as_array() {
                let mut pages = pages
                    .iter()
                    .filter(|page| page["type"] == "page" && page["subtype"].is_null());
                let best = pages
                    .clone()
                    .find(|page| page["url"].as_str() == Some(url))
                    .or_else(|| {
                        // A new profile has a single page (which might already
                        // have redirected). Don't guess among unrelated pages.
                        let only = pages.next()?;
                        pages.next().is_none().then_some(only)
                    });
                if let Some(target) = best.and_then(|page| page["targetId"].as_str()) {
                    break target.to_owned();
                }
            }
            if Instant::now() >= until {
                return Err(TIMEOUT.into());
            }
            smol::Timer::after(Duration::from_millis(100)).await;
        };
        let result = wire
            .request(
                "Target.attachToTarget",
                json!({"targetId": target, "flatten": true}),
                None,
                REQUEST_TIMEOUT,
            )
            .await?;
        self.page.session = result["sessionId"].as_str().ok_or(ATTACH_FAILED)?.into();
        wire.state.lock().unwrap().target = Some((target, self.page.session.clone()));
        self.page.request("Page.enable", json!({})).await?;
        if !gentle_core::web_browsers::is_web_url(url) {
            self.page.navigate("about:blank").await?;
        }
        let tree = self.page.request("Page.getFrameTree", json!({})).await?;
        let frame = &tree["frameTree"]["frame"];
        wire.state.lock().unwrap().main_frame = frame["id"].as_str().map(ToOwned::to_owned);
        if let Some(address) = frame["url"]
            .as_str()
            .filter(|address| super::tab::allowed_address(address))
        {
            self.url = address.to_owned();
        }
        let [width, height] = VIEWPORT;
        self.page
            .request(
                "Emulation.setDeviceMetricsOverride",
                json!({"width": width, "height": height, "mobile": false, "deviceScaleFactor": 0}),
            )
            .await?;
        Ok(())
    }

    /// A closed page can leave the Chromium process running (e.g. on macOS).
    pub fn close(&mut self) -> Option<Receiver<()>> {
        if self.stopped.is_some() {
            self.page.wire.close();
        }
        self.stopped.clone()
    }
}

impl Drop for Chrome {
    fn drop(&mut self) {
        self.close();
    }
}

#[derive(Clone)]
pub(in crate::features) struct Page {
    wire: Arc<Wire>,
    identity: u64,
    session: String,
}

impl Page {
    #[cfg(test)]
    pub(super) fn test_close(&self) {
        self.wire.close();
    }

    pub fn identity(&self) -> u64 {
        self.identity
    }

    pub fn is_closed(&self) -> bool {
        let state = self.wire.state.lock().unwrap();
        state.disconnected || state.target_closed
    }

    #[cfg(test)]
    pub(in crate::features) fn test_sent(&self) -> Vec<String> {
        self.wire.state.lock().unwrap().sent.clone()
    }

    async fn request(&self, method: &str, params: Value) -> Reply {
        self.wire
            .request(method, params, Some(&self.session), REQUEST_TIMEOUT)
            .await
    }

    pub async fn evaluate(&self, expression: &str) -> Result<String, String> {
        let reply = self
            .request(
                "Runtime.evaluate",
                json!({"expression": expression,"returnByValue": true,"awaitPromise": true}),
            )
            .await?;
        manual_browser::evaluate_result(&reply)
    }

    pub async fn screenshot(&self) -> Result<Vec<u8>, String> {
        let reply = self
            .wire
            .request(
                "Page.captureScreenshot",
                json!({"format": "png", "captureBeyondViewport": false}),
                Some(&self.session),
                Duration::from_secs(15),
            )
            .await?;
        STANDARD
            .decode(reply["data"].as_str().unwrap_or_default())
            .map_err(|_| "Invalid PNG data from the manual browser.".into())
    }

    pub async fn navigate(&self, url: &str) -> Result<(), String> {
        if !super::tab::allowed_address(url) {
            return Err("only http(s) pages open here".into());
        }
        let reply = self.request("Page.navigate", json!({"url": url})).await?;
        if let Some(message) = reply["errorText"].as_str() {
            return Err(message.into());
        }
        Ok(())
    }

    pub async fn reload(&self) -> Result<(), String> {
        self.request("Page.reload", json!({})).await.map(|_| ())
    }

    pub async fn history(&self, direction: i32) -> Result<(), String> {
        let reply = self.request("Page.getNavigationHistory", json!({})).await?;
        if let Some(index) = reply["currentIndex"]
            .as_i64()
            .and_then(|index| usize::try_from(index + i64::from(direction)).ok())
            && let Some(entry) = reply["entries"].get(index)
        {
            self.request(
                "Page.navigateToHistoryEntry",
                json!({"entryId": entry["id"]}),
            )
            .await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    #[ignore = "requires an installed supported browser and a desktop display"]
    fn real_manual_browser(cx: &mut gpui_kit::TestAppContext) {
        use super::super::{BrowserView, manual};
        use gentle_core::browser::Target;
        struct Scratch(std::path::PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let until = Instant::now() + Duration::from_secs(5);
                while PROFILE_IN_USE.load(Ordering::Acquire) && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(25));
                }
                std::fs::remove_dir_all(&self.0).unwrap();
            }
        }
        let scratch = Scratch(std::env::temp_dir().join(format!(
            "gentle-manual-browser-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )));
        std::fs::create_dir(&scratch.0).unwrap();
        let program = crate::platform::browsers::locate_manual(None)
            .expect("install a supported Chromium browser");
        // Cargo also builds the app for integration tests; this unit test
        // runs from the profile's deps directory, not from the app binary.
        #[cfg(windows)]
        let broker_program = std::env::current_exe()
            .unwrap()
            .parent()
            .and_then(Path::parent)
            .expect("Cargo test profile directory")
            .join("gentle-shell-gpui.exe");
        cx.update(gpui_kit::init);
        let executor = cx.executor();
        // Real CDP replies and timers wake GPUI tasks from outside the test thread.
        executor.allow_parking();
        let (tab, cx) =
            cx.add_window_view(|window, cx| BrowserView::new(scratch.0.clone(), window, cx));
        let (done, result) = std::sync::mpsc::channel();
        let task = tab.update_in(cx, |tab, window, cx| {
            let entity = tab.panel().read(cx).surface().clone();
            let scratch_path = scratch.0.clone();
            window.spawn(cx, async move |cx| {
                let navigation = async_channel::bounded(1);
                let browser = Chrome::launch(
                    &program,
                    &scratch_path,
                    "about:blank",
                    navigation.0.clone(),
                    #[cfg(windows)]
                    &broker_program,
                )
                .await
                .unwrap();
                let page = browser.page.clone();
                entity.update(cx, |surface, cx| surface.set_external(browser, navigation, cx));
                let dimensions = page
                    .evaluate("[innerWidth, innerHeight, devicePixelRatio]")
                    .await
                    .unwrap();
                let [width, height, dpr]: [f64; 3] = serde_json::from_str(&dimensions).unwrap();
                assert_eq!([width, height], VIEWPORT.map(f64::from));
                let png = page.screenshot().await.unwrap();
                let image = image::load_from_memory_with_format(&png, image::ImageFormat::Png).unwrap();
                assert_eq!(
                    [image.width(), image.height()],
                    [(width * dpr).round() as u32, (height * dpr).round() as u32]
                );
                println!(
                    "{}: viewport {width}x{height} @ DPR {dpr}; PNG {}x{}",
                    program.display(),
                    image.width(),
                    image.height()
                );
                page.evaluate(
                    "document.body.animate([{opacity:1},{opacity:.5}], 250);
                     document.body.animate([{opacity:1},{opacity:.5}], {duration:250,iterations:Infinity});
                     'started'",
                ).await.unwrap();
                page.evaluate(manual_browser::SETTLE_ANIMATIONS)
                    .await
                    .unwrap();
                assert_eq!(
                    page.evaluate(
                        "document.getAnimations().filter(a => a.playState === 'running').length"
                    )
                    .await
                    .unwrap(),
                    "1"
                );
                page.evaluate("document.body.animate([{opacity:1},{opacity:0}], 10000); 'started'")
                    .await
                    .unwrap();
                let before = Instant::now();
                page.evaluate(manual_browser::SETTLE_ANIMATIONS)
                    .await
                    .unwrap();
                assert!(before.elapsed() >= Duration::from_millis(2700));
                println!(
                    "Animation settle ignored an infinite animation and resolved at its deadline after {:?}",
                    before.elapsed()
                );
                let finite_setup = r#"document.getAnimations().forEach(a => a.cancel());
                    document.body.innerHTML = '<button id="moving" style="position:absolute;left:32px;top:32px">Continue</button>';
                    document.querySelector('#moving').animate(
                        [{transform:'translateX(0px)'},{transform:'translateX(200px)'}],
                        {duration:600,fill:'forwards'}); 'started'"#;
                page.evaluate(finite_setup).await.unwrap();
                let place = manual::Placement::External(page.identity());
                let finite = manual::capture(&entity, Target::parse("#moving"), |_| Ok(place), cx).await
                    .map(|(_, capture)| capture.marks);
                page.evaluate(r#"document.querySelector('#moving').animate(
                    [{transform:'translateX(0px)'},{transform:'translateX(800px)'}],
                    {duration:3000,direction:'alternate',iterations:Infinity}); 'started'"#).await.unwrap();
                let moving = manual::capture(&entity, Target::parse("#moving"), |_| Ok(place), cx).await
                    .map(|_| ());

                page.evaluate(r#"
                    document.getAnimations().forEach(a => a.cancel());
                    document.documentElement.style.scrollBehavior = 'smooth';
                    document.body.innerHTML = '<button id="below" style="position:absolute;left:32px;top:6000px;width:120px;height:40px;background:#ff0000;border:0"></button>';
                    addEventListener('scroll', () => {
                        const button = document.querySelector('#below');
                        const animation = button.animate(
                            [{transform:'translateX(0px)'},{transform:'translateX(200px)'}],
                            {duration:200,fill:'forwards'});
                        animation.onfinish = () => { button.id = 'retained'; };
                    }, {once:true});
                "#).await.unwrap();
                let below = manual::capture_before_action(&entity, Some(Target::parse("#below")), |_| Ok(place), cx).await
                    .map(|(_, evidence, skipped)| (evidence.map(|(capture, _)| capture), skipped));

                page.evaluate(r#"
                    const button = document.querySelector('#retained');
                    if (button) {
                        button.getBoundingClientRect = () => {
                            delete button.getBoundingClientRect;
                            button.animate([{opacity:1},{opacity:1}], 200).onfinish = () => {
                                button.getBoundingClientRect = () => {
                                    delete button.getBoundingClientRect;
                                    throw new Error('inconclusive measurement');
                                };
                            };
                            return button.getBoundingClientRect();
                        };
                    }
                "#).await.unwrap();
                let recovered = manual::capture_before_action(&entity, Some(Target::parse("#retained")), |_| Ok(place), cx).await
                    .map(|(_, evidence, skipped)| (evidence.map(|(capture, _)| capture.marks), skipped));

                page.evaluate(r#"
                    document.body.innerHTML = `
                        <button id="hidden" hidden>Hidden</button>
                        <button id="covered" style="position:absolute;left:10px;top:10px">Covered</button>
                        <div style="position:absolute;inset:0 0 auto;height:100px;background:white"></div>
                        <button id="oversized" style="position:absolute;top:100px;height:2000px">Too tall</button>
                        <iframe id="frame"></iframe>`;
                    scrollTo({top:0,behavior:'instant'});
                "#).await.unwrap();
                let mut skipped_marks = Vec::new();
                for target in ["#missing", "#hidden", "#covered", "#oversized", "#frame", "["] {
                    let capture = manual::capture_before_action(&entity, Some(Target::parse(target)), |_| Ok(place), cx).await;
                    skipped_marks.push(capture.map(|(_, evidence, skipped)| {
                        (evidence.map(|(capture, _)| capture.marks.len()), skipped)
                    }));
                }

                page.request("Page.close", json!({})).await.ok();
                let until = Instant::now() + REQUEST_TIMEOUT;
                while !page.is_closed() && Instant::now() < until {
                    smol::Timer::after(Duration::from_millis(25)).await;
                }
                assert_eq!(page.evaluate("true").await.unwrap_err(), CLOSED);
                let until = Instant::now() + REQUEST_TIMEOUT;
                while PROFILE_IN_USE.load(Ordering::Acquire) && Instant::now() < until {
                    smol::Timer::after(Duration::from_millis(25)).await;
                }
                let released = !PROFILE_IN_USE.load(Ordering::Acquire);
                done.send((finite, moving, below, recovered, skipped_marks, released)).unwrap();
            })
        });
        let timeout = Instant::now() + Duration::from_secs(50);
        let (finite, moving, below, recovered, skipped_marks, released) = loop {
            cx.run_until_parked();
            if let Ok(result) = result.try_recv() {
                break result;
            }
            assert!(
                Instant::now() < timeout,
                "real browser check did not complete"
            );
            std::thread::sleep(Duration::from_millis(10));
            executor.advance_clock(Duration::from_millis(10));
        };
        drop(task);
        tab.read_with(cx, |tab, cx| {
            let surface = tab.panel().read(cx).surface().read(cx);
            assert!(surface.external_page().is_some_and(Page::is_closed));
        });
        eprintln!("finite: {finite:?}; moving: {moving:?}; profile released: {released}");
        assert_eq!(
            (finite.as_ref().map(Vec::len), moving, released),
            (Ok(1), Err(manual::changed()), true)
        );
        let [gentle_core::manual::Mark::Rect(mark)] = finite.as_ref().unwrap().as_slice() else {
            panic!("expected one highlight");
        };
        assert_eq!(mark.x, 232. / f64::from(VIEWPORT[0]));
        let (capture, skipped) = below.unwrap();
        let capture = capture.expect("capture must retain its viewport");
        assert_eq!(skipped, None);
        let [gentle_core::manual::Mark::Rect(mark)] = capture.marks.as_slice() else {
            panic!("expected a highlight on the below-fold button");
        };
        assert_eq!(mark.x, 232. / f64::from(VIEWPORT[0]));
        assert_eq!(mark.width, 120. / f64::from(VIEWPORT[0]));
        assert!((mark.height - 40. / f64::from(VIEWPORT[1])).abs() < 1e-12);
        assert_eq!(recovered, Ok((Some(capture.marks.clone()), None)));
        let image = image::load_from_memory_with_format(&capture.png, image::ImageFormat::Png)
            .unwrap()
            .to_rgb8();
        let x = ((mark.x + mark.width / 2.) * f64::from(image.width())) as u32;
        let y = ((mark.y + mark.height / 2.) * f64::from(image.height())) as u32;
        // Chrome can color-convert the PNG to the attached display profile.
        let [r, g, b] = image.get_pixel(x, y).0;
        assert!(r > 200 && g < 80 && b < 80, "mark misses the red button");
        use manual::MarkSkipped::*;
        assert_eq!(
            skipped_marks,
            [NotFound, Hidden, Covered, OutsideViewport, Frame, BadTarget]
                .map(|reason| Ok((Some(0), Some(reason))))
        );
    }
}
