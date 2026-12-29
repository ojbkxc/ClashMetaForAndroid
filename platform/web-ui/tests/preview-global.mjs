import { normalizeProjection } from "../model.mjs";
import { mountWorkspace } from "../ui.mjs";
import { projection } from "./fixtures.mjs";
mountWorkspace(document.getElementById("app"), normalizeProjection(projection({global:true,host:"linux_headless"})), {fixture:true});
