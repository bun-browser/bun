//! A popup uses a separate, temporary WebView. The package has no Dioxus
//! interpreter, page handles, filesystem handler or general-purpose RPC.
use super::{bounds, platform, Event, Rect, SystemRenderer, WebView, WebViewBuilder};
use crate::engine::{Events, PopupBundle};
use anyhow::Result;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::{borrow::Cow, cell::RefCell, rc::Rc};
use wry::{http::Response, NewWindowResponse};

const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; base-uri 'none'; form-action 'none'; frame-src 'none'; object-src 'none'";

pub(crate) struct PopupHost {
    pub(super) parent: Rc<platform::Parent>,
    events: Events,
    pub id: u64,
    pub size: (i32, i32),
    pub web: Option<WebView>,
    pending: Rc<RefCell<Option<Value>>>,
    #[cfg(windows)]
    data: std::path::PathBuf,
}

impl SystemRenderer {
    pub(crate) fn popup_host(&self) -> PopupHost {
        PopupHost {
            parent: self.parent.clone(),
            events: self.events.clone(),
            id: 0,
            size: (360, 480),
            web: None,
            pending: Rc::default(),
            #[cfg(windows)]
            data: self.profile.data.with_file_name("extension-ui"),
        }
    }
}

impl PopupHost {
    pub fn close(&mut self) -> Option<Value> {
        self.web = None;
        self.size = (360, 480);
        self.pending.take()
    }

    pub fn place(&self, area: Rect) -> Result<()> {
        if let Some(web) = &self.web {
            platform::place(web, area)?;
        }
        Ok(())
    }

    pub fn open(
        &mut self,
        bundle: PopupBundle,
        area: Rect,
        name: &str,
        version: &str,
        storage: &Value,
    ) -> Result<()> {
        self.id += 1;
        let id = self.id;
        let events = self.events.clone();
        let pending = Rc::new(RefCell::new(None));
        self.pending = pending.clone();
        let script = format!(
            r#"(()=>{{
            const post = message => window.ipc.postMessage(message);
            addEventListener('keydown', e=>{{if(e.key==='Escape')post('close')}});
            window.close=()=>post('close');
            window.resizeTo=(w,h)=>post(JSON.stringify([Math.round(w), Math.round(h)]));
            const chrome=window.chrome ||= {{}};
            const data=Object.assign(Object.create(null), {} || {{}});
            function result(cb,v){{if(cb){{queueMicrotask(()=>cb(v));return}}return Promise.resolve(v)}}
            function save(cb){{post(JSON.stringify(data));return result(cb)}}
            chrome.storage={{local:{{
              get(keys, cb){{
                if(typeof keys==='function'){{cb=keys;keys=null}}
                const out=Object.create(null);
                if(keys==null)Object.assign(out,data);
                else {{
                  if(typeof keys==='string')keys=[keys];
                  if(!Array.isArray(keys)){{Object.assign(out,keys);keys=Object.keys(keys)}}
                  for(const k of keys)if(k in data)out[k]=data[k]
                }}
                return result(cb,out)
              }},
              set(items,cb){{Object.assign(data,items);return save(cb)}},
              remove(keys,cb){{for(const k of [keys].flat())delete data[k];return save(cb)}},
              clear(cb){{for(const k of Object.keys(data))delete data[k];return save(cb)}}
            }}}};
            chrome.runtime ||= {{}};
            chrome.runtime.getManifest=()=>({});
            chrome.runtime.getURL=p=>new URL(p,location.href).href;
            }})()"#,
            storage,
            json!({"name":name,"version":version})
        );
        #[cfg(windows)]
        let mut context = wry::WebContext::new(Some(self.data.clone()));
        #[cfg(windows)]
        let builder = {
            use wry::WebViewBuilderExtWindows;
            WebViewBuilder::new_with_web_context(&mut context)
                .with_additional_browser_args(super::WEBVIEW_ARGS)
                .with_browser_accelerator_keys(false)
        };
        #[cfg(not(windows))]
        let builder = WebViewBuilder::new();
        let builder = builder
            .with_bounds(bounds(area))
            .with_incognito(true)
            .with_autoplay(false)
            .with_clipboard(false)
            .with_devtools(false)
            .with_navigation_handler(|url| {
                url.starts_with("bunext://localhost/")
                    || url.starts_with("http://bunext.localhost/")
            })
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .with_download_started_handler(|_, _| false)
            .with_ipc_handler(move |message| {
                let raw = message.body();
                if raw.len() > 256 * 1024 {
                    return;
                }
                if raw == "close" {
                    let _ = events.send(Event::ClosePopup(id));
                } else if let Ok((width, height)) = serde_json::from_str::<(i32, i32)>(raw) {
                    let _ = events.send(Event::ResizePopup(id, width, height));
                } else if let Ok(data @ Value::Object(_)) = serde_json::from_str(raw) {
                    pending.replace(Some(data));
                }
            })
            .with_initialization_script(script)
            .with_url(format!("bunext://localhost/{}", bundle.entry))
            .with_custom_protocol("bunext".into(), move |_, request| {
                let path = request.uri().path().trim_start_matches('/');
                let result = bundle.files.get(path).and_then(|bytes| {
                    Some((PopupBundle::mime(path)?, STANDARD.decode(bytes).ok()?))
                });
                let (status, mime, data) = match result {
                    Some((mime, data)) => (200, mime, data),
                    None => (404, "text/plain", Vec::new()),
                };
                Response::builder()
                    .status(status)
                    .header("Content-Type", mime)
                    .header("X-Content-Type-Options", "nosniff")
                    .header("Content-Security-Policy", CSP)
                    .header("Cache-Control", "no-store")
                    .body(Cow::Owned(data))
                    .expect("constant popup response headers")
            });
        #[cfg(target_os = "linux")]
        let web = {
            use webkit2gtk::{PermissionRequestExt, WebViewExt};
            use wry::{WebViewBuilderExtUnix, WebViewExtUnix};
            let web = builder.build_gtk(self.parent.as_ref())?;
            web.webview().connect_permission_request(|_, request| {
                request.deny();
                true
            });
            web
        };
        #[cfg(windows)]
        let web = platform::popup(&self.parent, builder)?;
        #[cfg(target_os = "macos")]
        let web = builder.build_as_child(self.parent.as_ref().as_ref())?;
        self.web = Some(web);
        Ok(())
    }
}
