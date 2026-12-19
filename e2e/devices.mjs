// End-to-end check of the device menu: the real UI against the real engine and
// a simulated Spotify that has a Mac and a speaker.
//
// Run with `npm run build && cargo build -p dialedin-devserver && npm run e2e:devices`.
// The demo runs at real speed here, so the only thing that refreshes the list
// of devices within seconds is the open menu itself.

import { assert, run } from "./harness.mjs";

await run("devices", Number(process.env.DIALEDIN_E2E_PORT ?? 4749), async ({ page, base, rpc, until, shot }) => {
  await page.goto(base);
  // The page has to be listening before the demo starts, or it never hears of it.
  await page.getByRole("heading", { name: "One-time Spotify Setup" }).waitFor();
  await rpc("demo.start", { rate: 1 });
  await page.getByRole("button", { name: "Got it" }).click();
  const [list] = (await rpc("library.playlists")).items;
  await rpc("player.play", { source: { uri: list.uri, kind: "playlist", name: list.name, total: list.total } });
  await until("music plays", (s) => s.playback?.is_playing);

  const button = page.getByRole("button", { name: "Devices", exact: true });
  const menu = page.getByRole("menu");
  const row = (name) => menu.getByRole("menuitemradio", { name });
  const checked = async (name) => (await row(name).getAttribute("aria-checked")) === "true";
  const on = (device) => (s) => s.playback?.device.id === device && s.moving_to === null && s.playback.is_playing;

  console.log("the list, and a move to the speaker");
  await button.click();
  await row("This Mac").waitFor();
  assert((await menu.getByRole("menuitemradio").count()) === 2, "this Mac and the speaker are listed");
  assert((await checked("This Mac")) && !(await checked("Studio Monitor")), "the device that plays has the check mark");
  await shot("devices-1-list");
  await row("Studio Monitor").click();
  await until("music on the speaker", on("sim-speaker"));
  await page.getByTitle("Playing on Studio Monitor").waitFor();
  assert((await rpc("app.snapshot")).chosen_device === "sim-speaker", "the music moved to the speaker");

  console.log("this Mac with its Spotify app closed");
  await rpc("demo.scene", { name: "speaker" });
  await button.click();
  await menu.getByText("Opens Spotify in the background").waitFor();
  assert((await rpc("app.snapshot")).devices.length === 1, "Spotify lists the speaker only");
  assert((await menu.getByRole("menuitemradio").count()) === 2, "this Mac is offered all the same");
  await shot("devices-2-app-closed");
  await row("This Mac").click();
  await menu.getByText("Starting Spotify").waitFor();
  await shot("devices-3-starting");
  await until("music on this Mac", on("sim-mac"), 30_000);
  await menu.waitFor({ state: "detached" });
  await page.getByTitle("Playing on This Mac").waitFor();
  console.log("  ok  one click started Spotify here and moved the music");
  await button.click();
  assert(await checked("This Mac"), "this Mac has the check mark");
  await shot("devices-4-here");
  await page.keyboard.press("Escape");
  await menu.waitFor({ state: "detached" });

  console.log("a device that shows up while the menu is open");
  await rpc("demo.scene", { name: "speaker" });
  await button.click();
  await menu.getByText("Opens Spotify in the background").waitFor();
  await rpc("demo.scene", { name: "app_opened" });
  await menu.getByText("Opens Spotify in the background").waitFor({ state: "detached", timeout: 10_000 });
  assert((await rpc("app.snapshot")).here_device === "sim-mac", "the open menu found it without being closed");
  assert(await checked("Studio Monitor"), "the music is still on the speaker");
  await row("This Mac").click();
  await until("music on this Mac again", on("sim-mac"));
});
