import { mount } from "svelte";
import { invoke } from "@tauri-apps/api/core";
import "./app.css";
import App from "./App.svelte";
import Updater from "./Updater.svelte";

const target = document.getElementById("app")!;
invoke<[string, string] | null>("updater_info")
  .catch(() => null)
  .then((v) => (v ? mount(Updater, { target, props: { from: v[0], to: v[1] } }) : mount(App, { target })));
