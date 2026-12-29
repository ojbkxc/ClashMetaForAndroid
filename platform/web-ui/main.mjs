import { mountWorkspace } from "./ui.mjs";
import { OFFLINE } from "./model.mjs";
// Intentional: no adapter, URL, query option, local cache, or demo path.
// Production P0 must never invent a live service when opened as static files.
mountWorkspace(document.getElementById("app"), OFFLINE);
