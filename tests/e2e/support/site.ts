/** A small web server on this computer. */
import { type Server, createServer } from "node:http";
import type { AddressInfo } from "node:net";

export type Answer = string | { type: string; body: string };

export class Site {
  readonly address: string;
  /** Bodies of the pages by path. Everything else is missing (error 404). */
  readonly pages: Record<string, Answer>;
  /** What pages have sent to "/report". */
  readonly reports: string[] = [];
  private readonly requests: string[] = [];
  private readonly server: Server;

  private constructor(server: Server, pages: Record<string, Answer>) {
    this.server = server;
    this.pages = pages;
    this.address = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
    server.on("request", (request, response) => {
      const path = request.url ?? "";
      this.requests.push(path);
      if (path === "/report") {
        let body = "";
        request.setEncoding("utf8").on("data", (part: string) => (body += part));
        request.on("end", () => {
          this.reports.push(body);
          response.end();
        });
        return;
      }
      const page = this.pages[path];
      if (page === undefined) {
        response.writeHead(404, { "content-type": "text/html" }).end("<body style='background: red'>Missing");
      } else if (typeof page === "string") {
        response.writeHead(200, { "content-type": "text/html" }).end(`<!doctype html><meta charset="utf-8">${page}`);
      } else {
        response.writeHead(200, { "content-type": page.type }).end(page.body);
      }
    });
  }

  static async start(pages: Record<string, Answer>): Promise<Site> {
    const server = createServer();
    await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
    return new Site(server, pages);
  }

  /** How often a page was requested. */
  count = (path: string): number => this.requests.filter((r) => r === path).length;

  stop(): void {
    this.server.close();
    this.server.closeAllConnections();
  }
}
