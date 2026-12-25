// Keep edits in the live document. Never serialize form values or send them
// to the host. Scan for browser/script autofill only before an idle discard.
(() => {
    function empty(root) {
        if (root.nodeType === Node.DOCUMENT_NODE) {
            // Only a live, unedited document acknowledges the probe. Missing
            // initialization (including a newly attached frame) keeps it awake.
            const view = root.defaultView;
            if (!view || view.dispatchEvent(new view.Event("bun:unedited", {cancelable:true}))) return false;
        }
        for (const field of root.querySelectorAll("input,textarea,select,[contenteditable],iframe,frame")) {
            if (field.matches("iframe,frame")) {
                if (!field.contentDocument || !empty(field.contentDocument)) return false;
            } else if (field.isContentEditable && field.textContent) {
                return false;
            } else if (field.matches("select")) {
                const options = Array.from(field.options);
                const implicit = !field.multiple && field.size <= 1 && !options.some(o => o.defaultSelected);
                const first = implicit ? options.find(o => !o.matches(":disabled")) : null;
                if (options.some(o => o.selected !== (o.defaultSelected || o === first))) return false;
            } else if (field.matches("input[type=radio],input[type=checkbox]")) {
                if (field.checked !== field.defaultChecked) return false;
            } else if (field.matches("input[type=range],input[type=color]")) {
                if (field.value !== (field.defaultValue || (field.type === "range" ? "50" : "#000000"))) return false;
            } else if (!field.matches("input[type=hidden],input[type=submit],input[type=button],input[type=reset]") && field.value) {
                return false;
            }
        }
        for (const node of root.querySelectorAll("*")) {
            if (node.shadowRoot && !empty(node.shadowRoot)) return false;
        }
        return true;
    }
    try { return empty(document); } catch { return false; }
})()
