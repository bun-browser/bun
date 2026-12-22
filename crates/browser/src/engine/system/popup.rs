//! A popup uses a separate, temporary WebView. The package has no Dioxus
//! interpreter, page handles, filesystem handler or general-purpose RPC.
use super::{bounds, platform, Event, Rect, SystemRenderer, WebView, WebViewBuilder};
use crate::engine::{Events, PopupBundle};
use anyhow::Result;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::Value;
use std::{borrow::Cow, cell::RefCell, rc::Rc};
use wry::{http::Response, NewWindowResponse};

const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; base-uri 'none'; form-action 'none'; frame-src 'none'; object-src 'none'";

pub(crate) struct PopupHost {
    pub(super) parent: Rc<platform::Parent>,
    events: Events,
    pub id: u64,
    pub size: (i32, i32),
    pub web: Option<WebView>,
    pub opened_tab: bool,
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
            opened_tab: false,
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

    pub fn take_storage(&self) -> Option<Value> {
        self.pending.take()
    }

    pub fn reply(&self, id: u64, seq: u32, value: Value) -> Result<()> {
        if let Some(web) = self.web.as_ref().filter(|_| self.id == id) {
            // A response can contain untrusted page data: transport it as
            // a JSON string, never as executable text or an object literal.
            let data = serde_json::to_string(&value)?;
            let data = if data.len() <= 256 * 1024 {
                &data
            } else {
                "null"
            };
            web.evaluate_script(&format!(
                "window.__bunReply?.({seq},JSON.parse({}))",
                serde_json::to_string(data)?
            ))?;
        }
        Ok(())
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
        info: Value,
        storage: Option<&Value>,
    ) -> Result<()> {
        use ring::rand::{SecureRandom, SystemRandom};
        // Concurrent popups can share a WebView2 InPrivate environment.
        // Use distinct origins so Web Storage cannot cross package boundaries.
        let mut nonce = [0; 16];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| anyhow::anyhow!("popup origin unavailable"))?;
        let scheme = format!("bunext{:032x}", u128::from_le_bytes(nonce));
        let base = format!("{scheme}://localhost/");
        let origin = if cfg!(windows) {
            format!("http://{scheme}.localhost/")
        } else {
            base.clone()
        };
        self.id += 1;
        self.opened_tab = false;
        let id = self.id;
        let events = self.events.clone();
        let pending = Rc::new(RefCell::new(None));
        self.pending = pending.clone();
        let can_store = storage.is_some();
        let script = format!(
            r#"(()=>{{
            const post = message => window.ipc.postMessage(message);
            addEventListener('keydown', e=>{{if(e.key==='Escape')post('close')}});
            window.close=()=>post('close');
            window.resizeTo=(w,h)=>post(JSON.stringify([Math.round(w), Math.round(h)]));
            const chrome=window.chrome ||= {{}};
            const info=JSON.parse({});
            const data=Object.assign(Object.create(null), JSON.parse({}) || {{}});
            function result(cb,v){{if(cb){{queueMicrotask(()=>cb(v));return}}return Promise.resolve(v)}}
            function save(cb){{
                const message=JSON.stringify(data);
                if(new TextEncoder().encode(message).length>262144)throw Error('Storage limit exceeded');
                post(message);return result(cb)
            }}
            if({can_store})chrome.storage={{local:{{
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
            chrome.runtime.getManifest=()=>info.manifest;
            chrome.runtime.getURL=p=>new URL('/'+String(p||'').replace(/^\/+/,''),location.href).href;
            chrome.i18n={{
                getMessage:k=>info.messages[String(k).toLowerCase()]||'',
                getUILanguage:()=>info.locale
            }};
            let seq=0;
            const calls=new Map();
            window.__bunReply=(key,value)=>{{const done=calls.get(key);calls.delete(key);done?.(value)}};
            function call(method,args,cb){{
                const key=++seq, json=JSON.stringify({{method,seq:key,...args}});
                if(calls.size>=16 || new TextEncoder().encode(json).length>262136)return result(cb,null);
                const promise=new Promise(resolve=>{{
                    const timer=setTimeout(()=>window.__bunReply(key,null),10000);
                    calls.set(key,v=>{{clearTimeout(timer);resolve(v)}});
                    post('request:'+json)
                }});
                if(cb){{promise.then(cb);return}}return promise;
            }}
            chrome.tabs={{
                query:(q,cb)=>call('query',{{active:q?.active}},cb),
                create:(q,cb)=>call('create',{{url:q?.url}},cb),
                sendMessage:(tab,data,options,cb)=>call('sendMessage',{{tab,data}},typeof options==='function'?options:cb)
            }};
            chrome.action=chrome.browserAction={{
                setBadgeText:({{text}},cb)=>{{
                    info.badge=[...String(text||'')].slice(0,4).join('');
                    post('badge:'+info.badge);return result(cb)
                }},
                getBadgeText:(_,cb)=>result(cb,info.badge)
            }};
            }})()"#,
            serde_json::to_string(&info.to_string())?,
            serde_json::to_string(&storage.unwrap_or(&Value::Null).to_string())?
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
            .with_navigation_handler(move |url| url.starts_with(&origin))
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .with_download_started_handler(|_, _| false)
            .with_ipc_handler(move |message| {
                let raw = message.body();
                if raw.len() > 256 * 1024 {
                    return;
                }
                if raw == "close" {
                    let _ = events.send(Event::ClosePopup(id));
                } else if let Some(data) = raw.strip_prefix("request:") {
                    if let Ok(request) = serde_json::from_str(data) {
                        let _ = events.send(Event::PopupRequest(id, request));
                    }
                } else if let Some(text) = raw.strip_prefix("badge:") {
                    let _ = events.send(Event::PopupBadge(id, text.chars().take(4).collect()));
                } else if let Ok((width, height)) = serde_json::from_str::<(i32, i32)>(raw) {
                    let _ = events.send(Event::ResizePopup(id, width, height));
                } else if can_store {
                    if let Ok(data @ Value::Object(_)) = serde_json::from_str(raw) {
                        if pending.replace(Some(data)).is_none() {
                            let _ = events.send(Event::PopupStorage(id));
                        }
                    }
                }
            })
            .with_initialization_script(script)
            .with_url(format!("{base}{}", bundle.entry))
            .with_custom_protocol(scheme, move |_, request| {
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
