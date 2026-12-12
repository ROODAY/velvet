// A minimal SMTP server for e2e tests: it accepts every command, keeps each message's DATA, and sends nothing on.
// Enough for lettre over plain `smtp://` (EHLO, MAIL, RCPT, DATA, QUIT; anything else is answered 250).
import { createServer, type Server, type Socket } from "node:net";

export type SmtpSink = {
  port: number;
  /** Each message's DATA (headers and body, dot-unstuffed), oldest first. */
  messages: string[];
  stop(): Promise<void>;
};

export async function startSmtpSink(): Promise<SmtpSink> {
  const messages: string[] = [];
  const sockets = new Set<Socket>();
  const server: Server = createServer((socket) => {
    sockets.add(socket);
    socket.on("close", () => sockets.delete(socket));
    socket.on("error", () => socket.destroy());
    socket.setEncoding("latin1");
    let buffer = "";
    let data: string[] | null = null; // lines of the message being received
    const reply = (line: string) => socket.write(line + "\r\n");
    reply("220 sink.test ESMTP");
    socket.on("data", (chunk: string) => {
      buffer += chunk;
      let at: number;
      while ((at = buffer.indexOf("\r\n")) !== -1) {
        const line = buffer.slice(0, at);
        buffer = buffer.slice(at + 2);
        if (data !== null) {
          if (line === ".") {
            messages.push(data.join("\r\n"));
            data = null;
            reply("250 OK: kept");
          } else {
            data.push(line.startsWith("..") ? line.slice(1) : line);
          }
          continue;
        }
        const verb = line.split(" ")[0].toUpperCase();
        if (verb === "EHLO") {
          socket.write("250-sink.test\r\n250 8BITMIME\r\n");
        } else if (verb === "DATA") {
          data = [];
          reply("354 End data with <CR><LF>.<CR><LF>");
        } else if (verb === "QUIT") {
          reply("221 Bye");
          socket.end();
        } else {
          reply("250 OK");
        }
      }
    });
  });
  await new Promise<void>((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => resolve());
  });
  const addr = server.address();
  if (addr === null || typeof addr !== "object") throw new Error("smtp sink: no port");
  return {
    port: addr.port,
    messages,
    stop: () =>
      new Promise<void>((resolve) => {
        for (const s of sockets) s.destroy();
        server.close(() => resolve());
      }),
  };
}

/**
 * A plain message's body as text, its transfer encoding undone (lettre picks 7bit, quoted-printable or base64 by
 * content), so a link can be read out of it.
 */
export function messageText(message: string): string {
  const split = message.indexOf("\r\n\r\n");
  const headers = split === -1 ? message : message.slice(0, split);
  const body = split === -1 ? "" : message.slice(split + 4);
  if (/content-transfer-encoding:\s*base64/i.test(headers)) return Buffer.from(body.replace(/\s+/g, ""), "base64").toString("utf8");
  if (/content-transfer-encoding:\s*quoted-printable/i.test(headers)) {
    return body.replace(/=\r\n/g, "").replace(/=([0-9A-F]{2})/g, (_m, h: string) => String.fromCharCode(parseInt(h, 16)));
  }
  return body;
}
