import { mount } from "svelte";
import "../styles.css";
import Pin from "./Pin.svelte";

mount(Pin, { target: document.getElementById("app")! });
