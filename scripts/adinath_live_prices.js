#!/usr/bin/env node
/**
 * Live price scraper for https://www.adinathtrading.co.in/
 * Connects to the site's Socket.IO (v2 / EIO=3) feed and streams live rates.
 *
 * Usage:
 *   npm install socket.io-client@2.5.0
 *   node scripts/adinath_live_prices.js [--out prices.jsonl] [--once]
 */

const fs = require("fs");
const io = require("socket.io-client");

const SOCKET_URL = "https://starlineadmin.co.in:10001";
const PROJECT_NAME = "adinathjewellers";

const args = process.argv.slice(2);
const outIndex = args.indexOf("--out");
const outFile = outIndex !== -1 ? args[outIndex + 1] : null;
const runOnce = args.includes("--once");

const socket = io(SOCKET_URL, {
  transports: ["websocket", "polling"],
  reconnection: true,
  reconnectionDelay: 2000,
});

socket.on("connect", () => {
  console.error(`[${new Date().toISOString()}] Connected to ${SOCKET_URL}`);
  socket.emit("Client", PROJECT_NAME);
  socket.emit("room", PROJECT_NAME);
});

socket.on("message", (data) => {
  if (!data || !Array.isArray(data.Rate)) return;

  const timestamp = new Date().toISOString();
  const rates = data.Rate.map((r) => ({
    timestamp,
    symbolId: r.SymbolId,
    symbol: r.Symbol,
    source: r.Source,
    bid: r.Bid,
    ask: r.Ask,
    high: r.High,
    low: r.Low,
    mcxBid: r.McxBid,
    mcxAsk: r.McxAsk,
    premium: r.Premium,
    time: r.Time,
  }));

  const output = JSON.stringify(rates);
  console.log(output);

  if (outFile) {
    fs.appendFileSync(outFile, output + "\n", "utf8");
  }

  if (runOnce) {
    socket.close();
    process.exit(0);
  }
});

socket.on("connect_error", (err) => {
  console.error(`[${new Date().toISOString()}] Connection error:`, err.message);
});

socket.on("disconnect", (reason) => {
  console.error(`[${new Date().toISOString()}] Disconnected:`, reason);
});
