use dioxus::prelude::*;

/// Bun's original 16-unit toolbar symbols, shared by the shell and menus.
#[component]
pub(super) fn Icon(
    name: &'static str,
    #[props(default = 16)] size: u16,
    #[props(default = false)] filled: bool,
) -> Element {
    let path=match name {
        "back"=>"M9.8 3.4L5.2 8l4.6 4.6",
        "forward"=>"M6.2 3.4L10.8 8l-4.6 4.6",
        "up"=>"M3.4 10.3L8 5.7l4.6 4.6",
        "down"=>"M3.4 5.7L8 10.3l4.6-4.6",
        "stop"=>"M4.2 4.2l7.6 7.6M11.8 4.2l-7.6 7.6",
        "close"|"Exit"=>"M3.6 3.6l8.8 8.8M12.4 3.6l-8.8 8.8",
        "minimize"=>"M2.6 8h10.8",
        "reload"=>"M13 8a5 5 0 1 1-1.5-3.6M13 2.6v2.9h-2.9",
        "bookmarks"=>"M4 2.2h8a1 1 0 0 1 1 1v10.6l-5-3.1-5 3.1V3.2a1 1 0 0 1 1-1z",
        "star"=>"M8 1.9l1.9 3.9 4.3.6-3.1 3 .7 4.3L8 11.7l-3.8 2 .7-4.3-3.1-3 4.3-.6L8 1.9z",
        "shield"=>"M8 1.6l5 1.9v4.3c0 3-2.1 5.2-5 6.6-2.9-1.4-5-3.6-5-6.6V3.5l5-1.9z",
        "plus"=>"M8 3.2v9.6M3.2 8h9.6",
        "New Tab"=>"M8 5.6v4.8M5.6 8h4.8",
        "New Window"=>"M5 4.4V3.8A1.8 1.8 0 0 1 6.8 2h5.4A1.8 1.8 0 0 1 14 3.8v5.4A1.8 1.8 0 0 1 12.2 11h-.8",
        "History"=>"M2.6 8a5.4 5.4 0 1 0 1.6-3.8M2.4 2.4v2.7h2.7M8 5.2V8l2 1.4",
        "Downloads"=>"M8 2.2v7.4M5 6.8L8 9.8l3-3M2.8 12.2h10.4",
        "Extensions"=>"M6.2 2.2h2.1a1.3 1.3 0 0 1 0 2.6v1.3h2.6a1.3 1.3 0 0 1 0 2.6H8.3v2.6a1.3 1.3 0 0 1-2.6 0V9.4H3.6a1.3 1.3 0 0 1 0-2.6h2.1V4.8a1.3 1.3 0 0 1 .5-2.6z",
        "Settings"=>"M8 1.8v1.6M8 12.6v1.6M1.8 8h1.6M12.6 8h1.6M3.6 3.6l1.1 1.1M11.3 11.3l1.1 1.1M12.4 3.6l-1.1 1.1M4.7 11.3l-1.1 1.1",
        "General"=>"M2 4.5h5M10.5 4.5h3.5M2 11.5h2.5M8 11.5h6",
        "Appearance"=>"M2 6.1h12M5.9 6.1v7.3",
        "Transfer & Backup"=>"M2.4 5.4h9.2M9 2.8l2.6 2.6L9 8M13.6 10.6H4.4M7 8l-2.6 2.6L7 13.2",
        "Privacy & Security"=>"M5.4 7V5.2a2.6 2.6 0 0 1 5.2 0V7",
        "Shortcuts"=>"M4.4 6.5h1M7.5 6.5h1M10.6 6.5h1M5.2 9.6h5.6",
        "Help & Guide"=>"M3 2.8h7.4A2.6 2.6 0 0 1 13 5.4v7.8H5.2A2.2 2.2 0 0 0 3 15.4V2.8zM5.2 13.2H13",
        "About"|"About Bun"=>"M8 7.4v3.4M8 5.2h.01",
        "search"=>"M10.4 10.4l3.2 3.2",
        "flame"=>"M8 2.2c1.2 1.5 1.8 3 1.8 4.6 0 1.1-.4 1.9-1.1 2.6.4-.9.4-1.9-.1-2.9C7.4 8.3 6.4 10 6.4 12c0 .9.3 1.7.8 2.3-2.4-.4-4.2-2.4-4.2-4.9 0-2.9 2.2-5.4 5-7.2z",
        _=>"",
    };
    rsx! {
        svg { view_box:"0 0 16 16",width:"{size}",height:"{size}","aria-hidden":"true",
            stroke:"currentColor",stroke_width:"1.4",stroke_linecap:"round",stroke_linejoin:"round",fill:"none",
            if !path.is_empty() {
                path {d:path,fill:if filled {"currentColor"}else{"none"}}
            }
            match name {
                "heart"=>rsx! {
                    g {transform:"scale(.66667)",stroke:"none",
                        path { d:"M12 20.8c-.3 0-.6-.1-.8-.3C6.7 16.6 3.4 13.3 3.4 9.4 3.4 6.9 5.3 5 7.7 5c1.5 0 2.9.8 3.6 2 .7-1.2 2.1-2 3.6-2 2.4 0 4.3 1.9 4.3 4.4 0 3.9-3.3 7.2-7.8 11.1-.2.2-.5.3-.8.3z",fill:"currentColor"}
                        path { d:"M7.6 6.8c-1.1.2-1.9 1.1-1.9 2.3 0 .3.2.5.5.5s.5-.2.5-.5c0-.7.5-1.2 1.1-1.3.3 0 .5-.3.4-.6-.1-.2-.3-.4-.6-.4z",fill:"#fff",opacity:"0.34"}
                    }
                },
                "menu"=>rsx!{for y in ["3.6","8","12.4"] {circle {cx:"8",cy:y,r:"1.3",fill:"currentColor",stroke:"none"}}},
                "maximize"=>rsx!{rect {x:"3",y:"3",width:"10",height:"10",rx:"1.6"}},
                "Appearance"|"New Tab"|"Disposable tab"=>rsx!{rect {x:"2",y:"2.6",width:"12",height:"10.8",rx:"2.2"}},
                "New Window"=>rsx!{rect {x:"2",y:"4.4",width:"9.4",height:"8.6",rx:"2"}},
                "Widgets"=>rsx!{for (x,y) in [(2,2),(2,9),(9,2),(9,9)] {rect {x:"{x}",y:"{y}",width:"5",height:"5",rx:"1.4"}}},
                "Settings"=>rsx!{circle {cx:"8",cy:"8",r:"2.2"}},
                "General"=>rsx!{circle {cx:"8.8",cy:"4.5",r:"1.6"} circle {cx:"6.2",cy:"11.5",r:"1.6"}},
                "search"=>rsx!{circle {cx:"7.1",cy:"7.1",r:"4.3"}},
                "Privacy & Security"|"Maximum privacy"=>rsx!{rect {x:"3.4",y:"7",width:"9.2",height:"6.6",rx:"1.8"}},
                "Shortcuts"=>rsx!{rect {x:"1.8",y:"3.8",width:"12.4",height:"8.4",rx:"2"}},
                "About"|"About Bun"=>rsx!{circle {cx:"8",cy:"8",r:"6"}},
                _=>rsx!{},
            }
        }
    }
}
