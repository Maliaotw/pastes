import { mount } from "svelte";
import "../styles.css";
import Capture from "./Capture.svelte";

mount(Capture, { target: document.getElementById("app")! });
