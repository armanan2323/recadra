/** Names and expressions that are the same in Russian. */
export const SAME: string = [
  "LGPL version 3 or later",
  "github\\.com/armanan2323/recadra",
  "rtmps?://(server/app)?",
  "https?://",
  // Fields of a file name, files and paths.
  "\\{[a-z]+\\}",
  "[A-Z]:\\\\[^«»\"]+",
  "\\S+\\.(mkv|mp4|png|json)",
  "«licenses»",
  "body \\{.*\\}",
  "Windows Graphics Capture|Desktop Duplication|Segoe UI",
  "Intel Quick Sync|NVIDIA NVENC|AMD AMF|SVT-AV1|OpenH264",
  "NVIDIA|AMD|Intel|Quick Sync|FFmpeg|Windows|Recadra|English|Language",
  "TikTok|Shorts|Twitch|YouTube|OBS|Discord",
  "\\b(NVENC|AMF|MKV|MP4|MOV|AAC|Opus|FLAC|PCM|HEVC|AV1|sRGB|BT|HD|SD)\\b",
  "\\b(CSS|DLL|PATH|MIT|RTMP|GOP|RNNoise|WebView2?)\\b",
  "\\b(Ctrl|Alt|Shift|Delete|Esc|Enter|Home|End|F\\d+)\\b",
].join("|");

/**
 * All texts of the page with an English word, except where `translate="no"` says that they
 * are not meant for translation. The tests of the real program run this in its page, so it
 * must not use anything from outside.
 */
export function englishTexts(same: string): string[] {
  const attributes = ["aria-label", "aria-description", "aria-roledescription", "aria-valuetext"];
  attributes.push("data-tip", "placeholder", "title", "alt");
  const texts = new Set<string>();
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const element = node instanceof Element ? node : node.parentElement;
    if (element?.closest("script, style")) continue;
    if (node instanceof Element) attributes.forEach((name) => texts.add(node.getAttribute(name) ?? ""));
    else if (!element?.closest("[translate=no]")) texts.add(node.textContent ?? "");
  }
  const names = new RegExp(same, "g");
  return [...texts].filter((text) => /[a-z]{2}/i.test(text.replace(names, " ")));
}
