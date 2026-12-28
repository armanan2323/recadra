/** Streaming to a server on this computer, from the settings to what the server received. */
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { after, before, describe, it } from "node:test";
import {
  App,
  assertColor,
  folder,
  freePort,
  pixel,
  playbackErrors,
  played,
  probe,
  until,
} from "./support/app.ts";
import { Receiver } from "./support/receiver.ts";

/** Not keys of any service. They only have to be recognizable. */
const KEY = `e2e-${randomUUID()}`;
const SECOND_KEY = `e2e-${randomUUID()}`;

describe("streaming", () => {
  let app: App;
  let files: string;
  let server: string;
  let second: string;
  before(async () => {
    files = folder("streaming-received");
    server = `rtmp://127.0.0.1:${await freePort()}/live`;
    second = `rtmp://127.0.0.1:${await freePort()}/other`;
    app = await App.start("streaming");
    await app.addSource("Red", "color", { color: "#c02020", size: { width: 1920, height: 1080 } });
    await until("the encoder tests", async () => !(await app.snapshot()).encoders.testing, 90_000);
  });
  after(async () => {
    await Receiver.failAll();
    // Windows would keep the keys after the test.
    await app.call("delete_stream_key", { server: "first" });
    await app.call("delete_stream_key", { server: "second" });
    await app.quit();
  });

  const receive = (name: string) => Receiver.start(`${server}/${KEY}`, join(files, `${name}.mkv`));
  const phase = async () => (await app.status()).streamer.phase;
  const live = async (ms: number) => {
    const start = (await app.status()).streamer.stream?.output.duration_ms ?? 0;
    await until("the stream", async () => {
      const { phase: now, stream } = (await app.status()).streamer;
      return now === "live" && (stream?.output.duration_ms ?? 0) >= start + ms;
    });
  };
  const goLive = async () => {
    await app.button("Go live").click();
    const question = app.question("Go live?");
    await question.getByText(server).waitFor();
    await question.getByRole("button", { name: "Go live" }).click();
  };
  const end = async () => {
    await app.button(/^End stream/).click();
    await app.question("End the stream?").getByRole("button", { name: "End stream" }).click();
    await until("the end", async () => (await phase()) === "idle");
  };
  const check = (file: string, seconds: number) => {
    const { streams } = probe(file);
    const video = streams.find((s) => s.codec_type === "video");
    assert.deepEqual([video?.codec_name, video?.width, video?.height], ["h264", 1920, 1080]);
    assert.equal(streams.find((s) => s.codec_type === "audio")?.codec_name, "aac");
    assert.equal(playbackErrors(file), "");
    assertColor(pixel(file, 900, 500, seconds), [0xc0, 0x20, 0x20]);
  };

  it("keeps the stream key out of all files", async () => {
    await app.button("Set up streaming").click();
    const settings = app.dialog("Settings");
    await settings.getByRole("combobox", { name: "Service" }).selectOption({ label: "Other" });
    await settings.getByRole("textbox", { name: "Server" }).fill(server);
    await settings.getByPlaceholder("Paste your stream key").fill(KEY);
    await settings.getByRole("button", { name: "Save key" }).click();
    await settings.getByText("A key is saved.").waitFor();
    await settings.getByRole("button", { name: "Save and close" }).click();
    await settings.waitFor({ state: "detached" });
    await app.page.getByText("Ready to stream to").waitFor();
    assert.ok(!JSON.stringify(await app.snapshot()).includes(KEY));
  });

  it("sends picture and sound until the stream is ended", async () => {
    const receiver = await receive("simple");
    await goLive();
    await app.page.locator(".topbar").getByText("Live", { exact: false }).waitFor();
    await live(3000);
    await app.panel("Stream").getByText("Not encrypted").waitFor();
    await end();
    check(await receiver.received(), 1);
  });

  it("records at the same time", async () => {
    await app.recordHere();
    const receiver = await receive("both");
    await goLive();
    await live(500);
    await app.button("Record video").click();
    await until(
      "two seconds",
      async () => ((await app.status()).recorder.recording?.output.duration_ms ?? 0) >= 2000,
    );
    await app.button(/^Stop recording/).click();
    await app.notice("Recording saved");
    assert.equal(await phase(), "live");
    await end();
    check(await receiver.received(), 1);
    check((await app.lastRecording()).path, 1);
  });

  it("goes on after the connection was interrupted", async () => {
    const { profile } = (await app.snapshot()).profile;
    const reconnect = { ...profile.streaming.reconnect, initial_delay_s: 1, max_delay_s: 2 };
    await app.call("set_profile", {
      profile: { ...profile, streaming: { ...profile.streaming, reconnect } },
    });
    const first = await receive("before");
    await goLive();
    await live(1500);
    await first.fail();
    const stream = app.panel("Stream");
    await stream.getByText(/^Attempt \d+ of/).waitFor();
    assert.equal(await phase(), "reconnecting");
    const second = await receive("after");
    await stream.getByRole("button", { name: "Connect now" }).click();
    await until("the connection", async () => (await phase()) === "live", 15_000);
    await live(2000);
    await stream.getByText("Interruptions").waitFor();
    await end();
    check(await second.received(), 1);
  });

  it("explains that a server cannot be reached", async () => {
    await goLive();
    const box = app.page.locator(".notice-error");
    await box.waitFor({ timeout: 20_000 });
    const text = await box.innerText();
    assert.ok(!text.includes(KEY), "the message contains the key");
    assert.equal(await phase(), "idle");
    await box.getByRole("button", { name: "Dismiss" }).click();
  });

  it("works with Intel Quick Sync", async (t) => {
    const { encoders, profile } = await app.snapshot();
    if (!encoders.reports.some((r) => r.id === "h264_qsv" && r.state === "available")) {
      t.skip("This computer has no such encoder.");
      return;
    }
    const { streaming } = profile.profile;
    const change = (encoder: string | null) =>
      app.call("set_profile", {
        profile: {
          ...profile.profile,
          streaming: { ...streaming, video: { ...streaming.video, encoder } },
        },
      });
    await change("h264_qsv");
    const receiver = await receive("quick-sync");
    await goLive();
    await live(3000);
    const status = (await app.status()).streamer.stream;
    assert.equal(status?.encoder, "Intel Quick Sync H.264");
    assert.deepEqual(status.servers.map((s) => s.network.interruptions), [0]);
    await end();
    check(await receiver.received(), 1);
    await change(null);
  });

  describe("to two servers", () => {
    const receiveBoth = (name: string) =>
      Promise.all([
        receive(name),
        Receiver.start(`${second}/${SECOND_KEY}`, join(files, `${name}-second.mkv`)),
      ]);

    it("needs an address and a key for the second one", async () => {
      await app.menu("File", "Settings…");
      const settings = app.dialog("Settings");
      await settings.getByRole("button", { name: "Streaming" }).click();
      const group = settings.getByRole("region", { name: "Second server" });
      await group.getByText("Stream to a second service at the same time").click();
      await group.getByRole("combobox", { name: "Service" }).selectOption({ label: "Other" });
      await group.getByRole("textbox", { name: "Server" }).fill(second);
      await group.scrollIntoViewIfNeeded();
      await app.shot("second-server");
      await settings.getByRole("button", { name: "Save and close" }).click();
      await settings.waitFor({ state: "detached" });
      await app.button("Go live").click();
      await app.page.getByText("Enter the address and the stream key of the second server, or").waitFor();
      // The first key was saved with a button of its own, and this one is saved with the window.
      await group.getByPlaceholder("Paste your stream key").fill(SECOND_KEY);
      await settings.getByRole("button", { name: "Save and close" }).click();
      await settings.waitFor({ state: "detached" });
      await app.page.getByText("Ready to stream to").getByText(second).waitFor();
    });

    it("sends the same to both", async () => {
      const receivers = await receiveBoth("two");
      await app.button("Go live").click();
      const question = app.question("Go live?");
      await question.getByText(`${server} and ${second}`).waitFor();
      await question.getByRole("button", { name: "Go live" }).click();
      await live(3000);
      await app.shot("two-servers");
      await end();
      const received = await Promise.all(receivers.map((r) => r.received()));
      received.forEach((file) => check(file, 1));
      const [one = 0, two = 0] = received.map(played);
      assert.ok(one > 3 && Math.abs(one - two) < 0.1, `${one} and ${two} seconds`);
    });

    it("goes on with one when the other is interrupted", async () => {
      const { profile } = (await app.snapshot()).profile;
      const reconnect = { ...profile.streaming.reconnect, enabled: false };
      await app.call("set_profile", {
        profile: { ...profile, streaming: { ...profile.streaming, reconnect } },
      });
      const [first, other] = await receiveBoth("one-of-two");
      await goLive();
      await live(1500);
      await other.fail();
      await app.page.locator(".topbar").getByText("Live on 1 of 2").waitFor();
      const box = app.page.locator(".notice-error", { hasText: "no longer gets the stream" });
      const text = await box.innerText();
      assert.ok(text.includes(second) && !text.includes(SECOND_KEY), text);
      await app.shot("one-of-two");
      await box.getByRole("button", { name: "Dismiss" }).click();

      const again = await Receiver.start(`${second}/${SECOND_KEY}`, join(files, "one-of-two-again.mkv"));
      const part = app.panel("Stream").getByRole("region", { name: "Second server" });
      await part.getByRole("button", { name: "Connect now" }).click();
      await until("the connection", async () => {
        const { stream } = (await app.status()).streamer;
        return stream?.servers.every((s) => s.network.phase === "live") ?? false;
      });
      await live(2000);
      const { stream } = (await app.status()).streamer;
      assert.deepEqual(stream?.servers.map((s) => s.network.interruptions), [0, 1]);
      assert.equal(stream.servers[0]?.network.dropped, 0);
      await end();
      // Nobody noticed anything there.
      check(await first.received(), 1);
      check(await again.received(), 1);
    });
  });

  it("deletes the keys", async () => {
    const remove = async () => {
      await app.menu("File", "Settings…");
      const settings = app.dialog("Settings");
      await settings.getByRole("button", { name: "Streaming" }).click();
      for (const name of ["Server", "Second server"]) {
        const group = settings.getByRole("region", { name, exact: true });
        await group.getByRole("button", { name: "Delete", exact: true }).click();
        await app.question("Delete the stream key?").getByRole("button", { name: "Delete key" }).click();
        await group.getByPlaceholder("Paste your stream key").waitFor();
      }
      await settings.getByRole("button", { name: "Close" }).last().click();
    };
    await remove();
    await app.quit();
    app = await App.start("streaming", { keep: true });
    // The servers are still there, but not the keys.
    const { profile } = await app.snapshot();
    const { streaming } = profile.profile;
    assert.deepEqual([streaming.server, streaming.second.server], [server, second]);
    assert.deepEqual(profile.stream_keys_saved, []);
    await app.button("Set up streaming").waitFor();
    // Looks into everything that was written, also by the web view.
    const all = readdirSync(app.data, { recursive: true, withFileTypes: true }).filter((f) => f.isFile());
    const wrong = all.map((f) => join(f.parentPath, f.name)).filter((path) => {
      try {
        const content = readFileSync(path);
        return [KEY, SECOND_KEY].some(
          (key) => content.includes(key) || content.includes(Buffer.from(key, "utf16le")),
        );
      } catch {
        // The running program keeps a few files to itself.
        return false;
      }
    });
    assert.deepEqual(wrong, []);
  });
});
