import { render, screen, within } from "@testing-library/react";
import userEvent, { type UserEvent } from "@testing-library/user-event";
import type { ReactNode } from "react";
import { beforeEach, describe, expect, it } from "vitest";
import type { Profile } from "../bindings/Profile";
import type { ProfileState } from "../bindings/ProfileState";
import type { StreamServer } from "../bindings/StreamServer";
import { Dialogs } from "../dialogs/Dialogs";
import { app, load } from "../state/app";
import { openDialog, useView } from "../state/view";
import { backend } from "../test/backend";
import { sampleSnapshot } from "../test/sample";
import { DraftContext, useDraft } from "./draft";
import { RecordingPage, StreamingPage } from "./pages";

function Page({ children }: { children: ReactNode }) {
  return <DraftContext value={useDraft()}>{children}</DraftContext>;
}

const choices = (name: string) =>
  [...screen.getByRole<HTMLSelectElement>("combobox", { name }).options].map((o) => o.value);

describe("the recording settings", () => {
  beforeEach(() => load(sampleSnapshot()));

  it("offer only what fits into the file format", async () => {
    const user = userEvent.setup();
    render(
      <Page>
        <RecordingPage />
      </Page>,
    );
    await user.selectOptions(screen.getByRole("combobox", { name: "Video format" }), "av1");
    await user.selectOptions(screen.getByRole("combobox", { name: "Sound format" }), "opus");
    await user.selectOptions(screen.getByRole("combobox", { name: "File format" }), "mp4");
    expect(screen.getByRole("combobox", { name: "Video format" })).toHaveProperty("value", "av1");
    expect(choices("Sound format")).toEqual(["aac", "opus", "flac"]);

    await user.selectOptions(screen.getByRole("combobox", { name: "File format" }), "mov");
    expect(screen.getByRole("combobox", { name: "Video format" })).toHaveProperty("value", "h264");
    expect(choices("Video format")).toEqual(["h264", "hevc"]);
    expect(choices("Sound format")).toEqual(["aac", "pcm"]);
  });
});

describe("the streaming settings", () => {
  it("have an address and a key for each server", async () => {
    const user = userEvent.setup();
    load(sampleSnapshot());
    render(
      <Page>
        <StreamingPage />
      </Page>,
    );
    const first = within(screen.getByRole("region", { name: "Server" }));
    const second = within(screen.getByRole("region", { name: "Second server" }));
    expect(second.queryByRole("textbox")).toBeNull();
    expect(second.getByText(/send twice as much: up to 12\.3 Mbit\/s\.$/)).toBeTruthy();
    await user.click(second.getByRole("switch"));
    for (const group of [first, second]) {
      await user.selectOptions(group.getByRole("combobox", { name: "Service" }), "Other");
    }

    await user.type(first.getByRole("textbox", { name: "Server" }), "rtmps://one.example/app");
    await user.type(second.getByRole("textbox", { name: "Server" }), "rtmp://two.example");
    expect(second.getByText(/^The address needs a host and an application/)).toBeTruthy();
    await user.type(second.getByRole("textbox", { name: "Server" }), "/app");
    expect(second.getByText(/^This connection is not encrypted/)).toBeTruthy();
    expect(first.getByRole("textbox", { name: "Server" })).toHaveProperty("value", "rtmps://one.example/app");

    await user.type(second.getByPlaceholderText("Paste your stream key"), "abc{Enter}");
    expect(backend.sent("set_stream_key")).toEqual([{ server: "second", key: "abc" }]);
    expect(first.getByPlaceholderText("Paste your stream key")).toHaveProperty("value", "");
  });
});

const YOUTUBE = "rtmps://a.rtmps.youtube.com/live2";
const TWITCH = "rtmps://ingest.global-contribute.live-video.net/app";

/** Opens the settings of a profile with this address, and with a key if there is one. */
const open = (server: string, key = false) => {
  const snapshot = sampleSnapshot();
  snapshot.profile.profile.streaming.server = server;
  if (key) snapshot.profile.stream_keys_saved = ["first"];
  load(snapshot);
  useView.setState({ dialogs: [] });
  openDialog({ type: "settings", page: "streaming" });
  render(<Dialogs />);
};
const group = (name = "Server") => within(screen.getByRole("region", { name }));
const service = (name?: string) => group(name).getByRole<HTMLSelectElement>("combobox", { name: "Service" });
const doubt = () => group().queryByText(/Replace this one if it belongs to another service/);
const footer = (name: string) => screen.getByRole("button", { name });

describe("the streaming service", () => {
  const shown = () => service().selectedOptions[0]?.textContent;
  const address = () => group().queryByRole<HTMLInputElement>("textbox", { name: "Server" });

  it.each([
    ["", "Choose a service"],
    [YOUTUBE, "YouTube"],
    [" rtmps://a.rtmps.youtube.com:443/live2/ ", "YouTube"],
    [TWITCH, "Twitch"],
    [`${TWITCH}/{stream_key}`, "Twitch"],
  ])("is recognized by the address %j", (server, name) => {
    open(server);
    expect(shown()).toBe(name);
    // Nobody has to enter an address for it.
    expect(address()).toBeNull();
  });

  it.each(["rtmp://a.rtmp.youtube.com/live2", "rtmps://eun10.contribute.live-video.net/app", "rtmp://my.example/live"])(
    "leaves the address %j as it is",
    (server) => {
      open(server);
      expect(shown()).toBe("Other");
      expect(address()?.value).toBe(server);
    },
  );

  it("brings its address along", async () => {
    const user = userEvent.setup();
    open("");
    await user.click(group("Second server").getByRole("switch"));
    await user.selectOptions(service(), "YouTube");
    await user.selectOptions(service("Second server"), "Twitch");
    await user.click(footer("Save"));
    expect(backend.sent("set_profile")).toHaveLength(1);
    expect(backend.sent("set_profile")[0]).toMatchObject({
      profile: { streaming: { server: YOUTUBE, second: { enabled: true, server: TWITCH } } },
    });
  });

  it("opens the page with its key and says what it wants first", async () => {
    const user = userEvent.setup();
    open("");
    const button = () => group().queryByRole("button", { name: "Get key" });
    expect(button()).toBeNull();
    await user.selectOptions(service(), "YouTube");
    expect(group().getByText(/24 hours/)).toBeTruthy();
    await user.click(group().getByRole("button", { name: "Get key" }));
    await user.selectOptions(service(), "Twitch");
    expect(group().getByText(/two-factor authentication/)).toBeTruthy();
    await user.click(group().getByRole("button", { name: "Get key" }));
    expect(backend.sent("open_key_page")).toEqual([{ service: "youtube" }, { service: "twitch" }]);
    // Nobody knows where another service shows it.
    await user.selectOptions(service(), "Other");
    expect(button()).toBeNull();
  });

  it("does not take over the key of another one", async () => {
    const user = userEvent.setup();
    open(TWITCH, true);
    expect(doubt()).toBeNull();
    await user.selectOptions(service(), "YouTube");
    expect(doubt()).toBeTruthy();
    await user.selectOptions(service(), "Twitch");
    expect(doubt()).toBeNull();
  });

  it("knows a key that was entered for it", async () => {
    const user = userEvent.setup();
    open(TWITCH, true);
    await user.selectOptions(service(), "YouTube");
    await user.click(group().getByRole("button", { name: "Replace" }));
    await user.type(group().getByPlaceholderText("New stream key"), "abc{Enter}");
    expect(backend.sent("set_stream_key")).toEqual([{ server: "first", key: "abc" }]);
    expect(doubt()).toBeNull();
    // The new key is in use already, also when the change of the service is not wanted any more.
    await user.click(footer("Discard"));
    expect(shown()).toBe("Twitch");
    expect(doubt()).toBeTruthy();
  });

  it("can be chosen after its key was saved", async () => {
    const user = userEvent.setup();
    open("", true);
    await user.selectOptions(service(), "YouTube");
    expect(group().getByText("A key is saved.")).toBeTruthy();
    expect(doubt()).toBeNull();
  });

  it("does not forget the address of another one", async () => {
    const user = userEvent.setup();
    open("rtmp://my.example/live");
    await user.selectOptions(service(), "Twitch");
    await user.selectOptions(service(), "YouTube");
    expect(address()).toBeNull();
    await user.selectOptions(service(), "Other");
    expect(address()?.value).toBe("rtmp://my.example/live");
  });

  it("is the saved one again after the changes are discarded", async () => {
    const user = userEvent.setup();
    open(YOUTUBE);
    await user.selectOptions(service(), "Other");
    // The address of YouTube would be wrong for every other service.
    expect(address()?.value).toBe("");
    await user.click(footer("Discard"));
    expect(shown()).toBe("YouTube");
  });

  it("gets addresses of Twitch without the place of the key", async () => {
    const user = userEvent.setup();
    open("");
    await user.selectOptions(service(), "Other");
    await user.click(address() ?? document.body);
    await user.paste("rtmp://eun10.contribute.live-video.net/app/{stream_key}");
    expect(address()?.value).toBe("rtmp://eun10.contribute.live-video.net/app");
  });

  it("is found by its name and by what it stands for", async () => {
    const user = userEvent.setup();
    open(YOUTUBE);
    for (const word of ["twitch", "rtmp"]) {
      await user.clear(screen.getByRole("searchbox"));
      await user.type(screen.getByRole("searchbox"), word);
      expect(shown()).toBe("YouTube");
    }
  });
});

describe("a pasted stream key", () => {
  const field = (name?: string) => group(name).getByPlaceholderText<HTMLInputElement>(/stream key$/);
  const paste = async (user: UserEvent, name?: string) => {
    await user.click(field(name));
    await user.paste("abc ");
  };
  const KEY = [{ server: "first", key: "abc" }];

  it("is saved with everything else", async () => {
    const user = userEvent.setup();
    open("");
    await user.selectOptions(service(), "YouTube");
    await paste(user);
    await user.click(footer("Save and close"));
    // The address comes first, because the program can refuse it.
    expect(backend.calls.map((c) => c.command)).toEqual(["set_profile", "set_stream_key"]);
    expect(backend.sent("set_stream_key")).toEqual(KEY);
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("can be the only change", async () => {
    const user = userEvent.setup();
    open(YOUTUBE);
    expect(footer("Save")).toHaveProperty("disabled", true);
    await paste(user);
    await user.click(footer("Save"));
    expect(backend.calls.map((c) => c.command)).toEqual(["set_stream_key"]);
    expect(backend.sent("set_stream_key")).toEqual(KEY);
    // It is not saved twice.
    expect(field().value).toBe("");
    expect(footer("Save")).toHaveProperty("disabled", true);
  });

  it("does not get lost without a question", async () => {
    const user = userEvent.setup();
    open(YOUTUBE);
    await paste(user);
    await user.keyboard("{Escape}");
    const question = screen.getByRole("alertdialog", { name: "Discard your changes?" });
    await user.click(within(question).getByRole("button", { name: "Cancel" }));
    expect(field().value).toBe("abc ");
  });

  it("stays while another page is open", async () => {
    const user = userEvent.setup();
    open(YOUTUBE);
    await paste(user);
    await user.click(footer("Video"));
    expect(screen.queryByPlaceholderText(/stream key$/)).toBeNull();
    await user.click(footer("Streaming"));
    expect(field().value).toBe("abc ");
  });

  it("waits until the address is accepted", async () => {
    const user = userEvent.setup();
    open("");
    backend.fail("set_profile", { kind: "invalid_input", message: "The address is wrong." });
    await user.selectOptions(service(), "YouTube");
    await paste(user);
    await user.click(footer("Save and close"));
    expect(screen.getByRole("alert").textContent).toBe("The address is wrong.");
    expect(backend.sent("set_stream_key")).toEqual([]);
    expect(field().value).toBe("abc ");
  });

  it("stays in its field if it is refused", async () => {
    const user = userEvent.setup();
    open(YOUTUBE);
    backend.fail("set_stream_key", { kind: "invalid_input", message: "The key is wrong." });
    await paste(user);
    await user.click(footer("Save and close"));
    expect(screen.getByRole("alert").textContent).toBe("The key is wrong.");
    expect(field().value).toBe("abc ");
  });

  it("is left out when its server is switched off again", async () => {
    const user = userEvent.setup();
    open(YOUTUBE);
    const second = group("Second server").getByRole("switch");
    await user.click(second);
    await paste(user, "Second server");
    await user.click(second);
    expect(footer("Save")).toHaveProperty("disabled", true);
  });

  it("belongs to the service that is saved with it", async () => {
    const user = userEvent.setup();
    open(TWITCH, true);
    // The program keeps what it gets, and says so.
    const keep = (part: Partial<ProfileState>) =>
      load({ ...sampleSnapshot(), profile: { ...app().profile, ...part } });
    backend.on("set_profile", ({ profile }) => keep({ profile: profile as Profile }));
    backend.on("set_stream_key", ({ server }) => keep({ stream_keys_saved: [server as StreamServer] }));
    await user.selectOptions(service(), "YouTube");
    await user.click(footer("Replace"));
    await paste(user);
    expect(doubt()).toBeTruthy();
    await user.click(footer("Save"));
    expect(group().getByText("A key is saved.")).toBeTruthy();
    expect(doubt()).toBeNull();
    await user.selectOptions(service(), "Twitch");
    expect(doubt()).toBeTruthy();
  });

  it("is forgotten with the other changes", async () => {
    const user = userEvent.setup();
    open(YOUTUBE, true);
    await user.click(footer("Replace"));
    await paste(user);
    await user.click(footer("Discard"));
    expect(group().getByText("A key is saved.")).toBeTruthy();
    expect(backend.sent("set_stream_key")).toEqual([]);
  });
});
