import { expect } from '@playwright/test';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createInterface } from 'node:readline';

const children = [];
const homes = [];

export function wave(seconds = 6, radians = 0.04) {
  const size = 48000 * 2 * seconds;
  const data = Buffer.alloc(44 + size);
  data.write('RIFF');
  data.writeUInt32LE(36 + size, 4);
  data.write('WAVEfmt ', 8);
  data.writeUInt32LE(16, 16);
  data.writeUInt16LE(1, 20);
  data.writeUInt16LE(1, 22);
  data.writeUInt32LE(48000, 24);
  data.writeUInt32LE(96000, 28);
  data.writeUInt16LE(2, 32);
  data.writeUInt16LE(16, 34);
  data.write('data', 36);
  data.writeUInt32LE(size, 40);
  for (let i = 0; i < size / 2; i++) data.writeInt16LE(Math.round(Math.sin(i * radians) * 10000), 44 + i * 2);
  return data;
}

async function launch(binary, command, home) {
  const child = spawn(binary, [command], { env: { HOME: home, PATH: '' }, stdio: ['ignore', 'pipe', 'inherit'] });
  children.push(child);
  const lines = createInterface({ input: child.stdout });
  for await (const line of lines) {
    const log = JSON.parse(line);
    if (log.kind === 'service' && log.event === 'listening') {
      child.stdout.resume();
      return log.url ?? new URL(log.device_url).origin;
    }
  }
  throw new Error(`${command} failed to start`);
}

export async function startLibrary(audio, count, seconds = 6, radians = 0.04, bufferMiB = 2, family = 'ipv4') {
  const binary = process.env.HIBARI_BIN ?? JSON.parse(readFileSync('.craftguild/hibari/receipt.json')).context.output;
  const home = mkdtempSync(join(tmpdir(), 'hibari-'));
  homes.push(home);
  const music = join(home, 'Music');
  const config = join(home, '.config/hibari');
  mkdirSync(music);
  mkdirSync(join(home, 'Movies'));
  mkdirSync(config, { recursive: true });
  const bind = family === 'ipv6' ? 'bind = ["::1"]\n' : 'bind = ["127.0.0.1"]\n';
  const dlnaBind = family === 'dual' ? '' : bind;
  const uiBind = family === 'ipv6' ? bind : '';
  writeFileSync(join(config, 'config.toml'), `scan_seconds = 1
buffer_mib = ${bufferMiB}
audio = '${audio}'

[dlna]
port = 0
discovery = false
${dlnaBind}

[ui]
port = 0
${uiBind}`);
  const bytes = Array.isArray(seconds) ? seconds.map(duration => wave(duration, radians)) : [wave(seconds, radians)];
  for (let i = 1; i <= count; i++) writeFileSync(join(music, `Song ${String(i).padStart(2,'0')}.wav`), bytes[i - 1] ?? bytes[0]);
  await launch(binary, 'server', home);
  const url = await launch(binary, 'ui', home);
  // The listening event can precede the initial scan.
  const query = '{ library(input:{page:0,search:"",musicOnly:false}) { total } }';
  await expect.poll(async () => (await graphql(url, query)).library.total).toBe(count);
  return { home, url };
}

export async function graphql(url, query, variables = {}) {
  const response = await fetch(url + '/graphql', {
    method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ query, variables }),
  });
  const { data, errors } = await response.json();
  if (errors) throw new Error(errors[0].message);
  return data;
}

export function operation(name) {
  return response => response.url().endsWith('/graphql') && response.request().postDataJSON()?.query.includes(name);
}

export async function stopLibraries() {
  for (const child of children) {
    if (child.exitCode === null && child.signalCode === null) {
      const exited = once(child, 'exit');
      child.kill();
      await exited;
    }
  }
  for (const home of homes) rmSync(home, { recursive: true, force: true });
}
