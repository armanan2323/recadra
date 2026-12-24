/**
 * The complete address of a web page, or `null` if the text is something else. The first part
 * may be missing, like in a browser.
 */
export function pageAddress(text: string): string | null {
  const typed = text.trim();
  // "localhost:8080" has a port, but "C:\\overlay.html" and "mailto:someone" are no pages.
  if (!typed || /^[a-z][a-z\d+.-]*:(?!\/\/|\d)/i.test(typed)) return null;
  // Servers on this computer or in the local network rarely have a certificate.
  const near = /^(localhost|127\.|10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.|\[)/i.test(typed);
  const full = /^[a-z][a-z\d+.-]*:\/\//i.test(typed) ? typed : `${near ? "http" : "https"}://${typed}`;
  if (!/^https?:\/\//i.test(full) || !URL.canParse(full)) return null;
  return full.replace(/^https?/i, (scheme) => scheme.toLowerCase());
}
