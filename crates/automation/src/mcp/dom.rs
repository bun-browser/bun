//! Expressions sent to the *page* JavaScript engine. Untrusted values are JSON
//! string literals; only execute_js accepts a caller-provided expression.
use crate::TabId;
use anyhow::{ensure, Result};
use rmcp::schemars;
use serde::Deserialize;
use serde_json::json;

fn select(selector: &str, action: &str) -> Result<String> {
    ensure!(
        !selector.trim().is_empty() && selector.len() <= 4096,
        "invalid selector length"
    );
    Ok(format!(
        "(()=>{{const el=document.querySelector({});if(!el)throw Error('no matching element');{action}}})()",
        json!(selector)
    ))
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Read {
    pub tab_id: Option<TabId>,
    selector: Option<String>,
    /// Zero-based UTF-16 offset.
    offset: Option<u32>,
    /// Max UTF-16 units. Default 100000, maximum 1000000.
    limit: Option<u32>,
}

impl Read {
    pub fn read(self, html: bool) -> Result<String> {
        let start = u64::from(self.offset.unwrap_or_default());
        let end = start + u64::from(self.limit.unwrap_or(100_000).clamp(1, 1_000_000));
        let property = if html { "outerHTML" } else { "innerText" };
        select(
            self.selector
                .as_deref()
                .unwrap_or(if html { "html" } else { "body" }),
            &format!("return (el.{property}??el.textContent??'').slice({start},{end})"),
        )
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Element {
    pub tab_id: Option<TabId>,
    selector: String,
}

impl Element {
    pub fn click(self) -> Result<String> {
        select(&self.selector, "if(!el.getClientRects().length||getComputedStyle(el).visibility==='hidden'||el.matches(':disabled,[aria-disabled=true]'))throw Error('not actionable');el.scrollIntoView({block:'center'});el.click();return true")
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Fill {
    pub tab_id: Option<TabId>,
    selector: String,
    value: String,
}

impl Fill {
    pub fn fill(self) -> Result<String> {
        ensure!(self.value.len() <= 65_536, "value exceeds 64 KiB");
        select(&self.selector, &format!(
            "if(!el.matches('input,textarea,select')||el.matches(':disabled,[readonly],[type=file],[type=hidden],[type=checkbox],[type=radio]'))throw Error('not editable');\
             const set=Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el),'value')?.set;\
             set.call(el,{});for(const type of ['input','change'])el.dispatchEvent(new Event(type,{{bubbles:true}}));return true",
            json!(self.value)
        ))
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Scroll {
    pub tab_id: Option<TabId>,
    selector: Option<String>,
    pixels: Option<i32>,
}

impl Scroll {
    pub fn scroll(self) -> Result<String> {
        if let Some(selector) = self.selector {
            return select(&selector, "el.scrollIntoView({block:'center'});return true");
        }
        Ok(format!(
            "(()=>{{window.scrollBy(0,{});return window.scrollY}})()",
            self.pixels.unwrap_or(600)
        ))
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Wait {
    pub tab_id: Option<TabId>,
    selector: Option<String>,
    text: Option<String>,
    pub timeout_ms: Option<u64>,
}

impl Wait {
    pub fn predicate(&self) -> Result<String> {
        let selector = self.selector.as_deref().unwrap_or("body");
        let text = self.text.as_deref().unwrap_or_default();
        ensure!(
            self.selector.is_some() || !text.is_empty(),
            "provide selector or text"
        );
        ensure!(
            selector.len() <= 4096 && text.len() <= 65_536,
            "condition too long"
        );
        Ok(format!(
            "(()=>{{const e=document.querySelector({});return !!(e&&e.getClientRects().length&&getComputedStyle(e).visibility!=='hidden'&&(e.innerText??'').includes({}))}})()",
            json!(selector), json!(text)
        ))
    }
}

pub(super) const INSPECT: &str = r#"(()=>{
    const items=[];
    for (const e of document.querySelectorAll('a[href],button,input:not([type=hidden]),textarea,select,[role=button],[role=link],[contenteditable=true]')){
        if (!e.getClientRects().length || getComputedStyle(e).visibility==='hidden') continue;
        const path=[];
        for(let n=e;n;n=n.parentElement){
            if(n.id){path.unshift('#'+CSS.escape(n.id));break}
            let i=1;
            for(let s=n.previousElementSibling;s;s=s.previousElementSibling) i++;
            path.unshift(n.localName+':nth-child('+i+')');
        }
        items.push({selector:path.join(' > '),tag:e.localName,role:e.getAttribute('role'),
            label:(e.getAttribute('aria-label')||e.labels?.[0]?.innerText||e.placeholder||e.title||e.innerText||'').trim().slice(0,180),
            disabled:e.matches(':disabled,[aria-disabled=true]')});
        if(items.length===150)break;
    }
    return {title:document.title,url:location.href,items};
})()"#;
