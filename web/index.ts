/*! Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca). */
/**
 * The face of the CODEC rack (MOIP (Media over Internet Protocol) → CODEC): ten M429 Codec Link modules, one for each link of the Tap.
 *
 * Why: the user asked for it (XTM.WBSps.ca#123, the DSP (Digital Signal Processing) audit of 2026-12-13; the model number M429 and the repository name
 * Codec-Link.WBSps.ca are the user's, 2026-12-13): MP3 / AAC (Advanced Audio Coding) / Opus to and from one far address over the internet,
 * for a remote commentary position, a return feed, an IFB (Interruptible Foldback) over the internet or a station's web stream. This file
 * draws the modules and sends the clicks; codec.ts holds the state.
 *
 * One M429 (top to bottom):
 * - NAME: yellow, the user's label (8 characters). Click it to type.
 * - SEND: INPUT (the flow it sends; click for the list), TO (the far end: HOST:PORT for RTP (Real-time Transport Protocol) or HTTP (HyperText Transfer Protocol), or
 *   HTTPS://HOST:PORT/MOUNT for an HTTPS (HyperText Transfer Protocol Secure) streaming server; click to type), FORMAT (codec and kilobits per second; click for the list), the
 *   lamp (green while it sends, red on an error) and the SEND key.
 * - RECEIVE: FROM (PORT, GROUP:PORT, or an HTTP stream URL (Uniform Resource Locator); click to type), FORMAT (the codec it expects; HTTP finds
 *   it by itself; its list also sets JITTER, the buffer in milliseconds, which the pointer shows), the lamp and the RECEIVE key; the bars (the pair it
 *   sends, then the pair it receives), and OUT: the
 *   flow `wbs-codec-rx-<n>` for the router, green while audio comes, with "<n> SLIP" and the loss in red only when
 *   there are some.
 * - The model number M429 top right; the brand top left by theme.
 *
 * MP3 and AAC, and HTTP, need GStreamer on the Tap's machine; without it such a module shows a dot alarm.
 */

import { registerApiHover, type ApiTarget } from '../../src/app/api-hover';
import { dotName, twoLines, setDotAlarm } from '../../src/views/xtm/lib/dot-name';
import { openDotMenu, dotMenuOpenFrom, closeDotMenu, type DotChoice } from '../../src/views/xtm/lib/dot-select';
import { openDotKeyboard } from '../../src/views/xtm/lib/dot-keyboard';
import { racks } from '../../src/audio/engine/racks';
import { heldPick, pickWindow } from '../../src/modules/flow-options';
import { Pod22Rack8 } from '../../src/meters/pod22';
import { codec, type Link, type LinkChange, type CodecName } from './codec';
import './codec.css';
import { escapeMarkup } from '../../src/core/escape-markup';

/** The width of each dot-matrix screen, in characters. Why: all screens on the module have the same width. */
const COLUMNS = 8;
/** The model number top right. Why: the user's number for the Codec Link Module (2026-12-13). */
const MODEL = 'M429';
/** The jitter buffer steps offered, milliseconds. Why: a LAN (Local Area Network) needs 20, a good internet path 60, a poor one 200 or more. */
const JITTERS = [20, 40, 60, 80, 120, 200, 500, 1000];

/** Gives a value on one row, or two when it is longer than one row of 8. Why: addresses are often longer. */
const two = (text: string, colour: 'yellow' | 'green' | 'red'): string =>
  `<span class="cdc-two">${twoLines(text, COLUMNS).filter((line, lineIndex) => lineIndex === 0 || line).map((line) => dotName(line || ' ', COLUMNS, '', colour)).join('')}</span>`;

/**
 * Gives the four bar slots of a link: the pair it sends, then the pair it receives. Why: one meter for the module
 * (the micro POD-22 bars in pairs), so the module fits the rack's height.
 */
const bars = (linkNumber: number): string =>
  `<div class="rc-tx-bars cdc-bars" data-cdc-bars="${linkNumber}">${[0, 2].map((pairStart) => `<span class="rc-tx-pair" title="${pairStart ? 'RECEIVE' : 'SEND'}"><div class="rc-tx-bar" data-meter-ch="${pairStart}"></div><div class="rc-tx-bar" data-meter-ch="${pairStart + 1}"></div></span>`).join('')}</div>`;

/** Gives the TO text of the send side, as the keyboard edits it. Why: one screen sets RTP or HTTP and the address. */
export function toText(link: Link): string {
  const transmit = link.tx;
  if (!transmit.host) return '';
  return transmit.transport === 'http' ? `${transmit.tls ? 'HTTPS' : 'HTTP'}://${transmit.host}:${transmit.port}${transmit.mount}` : `${transmit.host}:${transmit.port}`;
}

/**
 * Reads a TO text: HOST:PORT (RTP), or HTTP[S]://[SOURCE:PASSWORD@]HOST[:PORT]/MOUNT (a streaming server source; the
 * port by default is 8000 for HTTP and 443 for HTTPS, which uses TLS (Transport Layer Security)). Gives the send fields, or null when it is neither.
 *
 * Why: the keyboard types capitals; host names and mount points are kept in small letters (the API (Application Programming Interface) takes any).
 */
export function parseTo(text: string): LinkChange['tx'] | null {
  const trimmed = text.trim();
  const httpMatch = /^HTTP(S?):\/\/(?:[^:@/\s]*:([^@/\s]*)@)?([^:/\s]+)(?::(\d{1,5}))?(\/\S*)?$/i.exec(trimmed);
  if (httpMatch) {
    const transmit: NonNullable<LinkChange['tx']> = { transport: 'http', tls: httpMatch[1] !== '', host: httpMatch[3]!.toLowerCase(), port: +(httpMatch[4] ?? (httpMatch[1] ? 443 : 8000)), mount: (httpMatch[5] ?? '/live').toLowerCase() };
    if (httpMatch[2] !== undefined) transmit.password = httpMatch[2];
    return transmit.port! > 0 && transmit.port! < 65536 ? transmit : null;
  }
  const hostPortMatch = /^([^:/\s]+):(\d{1,5})$/.exec(trimmed);
  return hostPortMatch && +hostPortMatch[2]! > 0 && +hostPortMatch[2]! < 65536 ? { transport: 'rtp', host: hostPortMatch[1]!.toLowerCase(), port: +hostPortMatch[2]! } : null;
}

/** Gives the FROM text of the receive side. Why: one screen sets the port, a group, or an HTTP URL. */
export function fromText(link: Link): string {
  const receive = link.rx;
  if (receive.transport === 'http') return receive.url.toUpperCase();
  return receive.group ? `${receive.group}:${receive.port}` : String(receive.port);
}

/** Reads a FROM text: PORT, GROUP:PORT, or an HTTP(S) URL. Gives the receive fields, or null. */
export function parseFrom(text: string): LinkChange['rx'] | null {
  const trimmed = text.trim();
  if (/^HTTPS?:\/\/\S+$/i.test(trimmed)) return { transport: 'http', url: trimmed.replace(/^HTTPS?:\/\/[^/]+/i, (matched) => matched.toLowerCase()).replace(/(\/[^?]*)/, (matched) => matched.toLowerCase()) };
  const portMatch = /^(?:(\d{1,3}(?:\.\d{1,3}){3}):)?(\d{4,5})$/.exec(trimmed);
  return portMatch && +portMatch[2]! >= 1024 && +portMatch[2]! < 65536 ? { transport: 'rtp', group: portMatch[1] ?? '', port: +portMatch[2]! } : null;
}

/** Gives the lamp class and its tip of one side. Why: lit = live, red = an error, dark = off. */
function lamp(on: boolean, live: boolean, error: string, what: string): [string, string] {
  if (!on) return ['', `${what}: off`];
  if (live) return ['lit', `${what}: live`];
  return error ? ['bad', `${what}: ${error}`] : ['', `${what}: waiting`];
}

/** Tells if a side needs GStreamer: MP3, AAC, or HTTP. Why: only those show the NO GSTREAMER alarm. */
const needsGstreamer = (codecName: CodecName, transport: string): boolean => codecName !== 'opus' || transport === 'http';

/**
 * Gives the HTML (HyperText Markup Language) of one M429 module.
 *
 * Why: the face draws the rack again from the state at each change. Without a Tap, the module is idle (NO TAP).
 */
function linkHtml(link: Link): string {
  const on = codec.online;
  const idle = on ? '' : ' ir-idle';
  const transmit = link.tx, receive = link.rx, transmitStats = transmit.stats, receiveStats = receive.stats;
  // A flow that is gone stays picked: its name and GONE, never its id (src/modules/flow-options.ts, XTM (Ward-Beck XTM console) issue 444).
  const inName = !on ? 'NO TAP' : transmit.src ? pickWindow(transmit.src, '', COLUMNS, 1).text : 'NO INPUT';
  const to = toText(link) || 'NOT SET';
  const formatText = `${transmit.codec.toUpperCase()} ${transmit.kbps}${transmit.codec === 'ac3' ? ` ${transmit.dialmode === 'agile' ? 'AG' : transmit.preset ? `P${transmit.preset}` : 'DN'}${transmit.stats.dialnorm_now ?? (transmit.preset ? transmit.presets?.['ABCD'.indexOf(transmit.preset)] : transmit.dialnorm)}` : ''}`;
  const [transmitLamp, transmitTip] = lamp(transmit.on, transmitStats.live, codec.refused[link.n] || transmitStats.error, 'SEND');
  const [receiveLamp, receiveTip] = lamp(receive.on, receiveStats.live, receiveStats.error, 'RECEIVE');
  const receiveFormat = receive.transport === 'http' ? 'AUTO' : receive.codec.toUpperCase();
  const lossPercent = Math.round(receiveStats.loss * 1000) / 10;
  const extra = [receiveStats.slips > 0 ? `${receiveStats.slips} SLIP` : '', receive.on && lossPercent > 0 ? `${lossPercent}% LOSS` : ''].filter(Boolean);
  const gstreamerMissing = codec.state.gstreamer.missing.length > 0 && ((transmit.on && needsGstreamer(transmit.codec, transmit.transport)) || (receive.on && needsGstreamer(receive.codec, receive.transport)));
  const receiveTitle = `${receive.flow}: the MXL flow it writes, for the router. ${receiveStats.packets} packets, ${receiveStats.kbps_now} kb/s, ${receiveStats.lost} lost, ${receiveStats.late} late, network jitter ${receiveStats.net_jitter_ms} ms, buffer ${receiveStats.buffer_ms} ms${receiveStats.concealed ? `, ${receiveStats.concealed} samples concealed` : ''}`;
  return `<section class="wbs-mod ir-mod cdc-mod" data-cdc="${link.n}" aria-label="M429 Codec Link ${link.n}">
    <div class="wbs-mod-top"><span>WBS</span><i class="wbs-screw"></i><span>${MODEL}</span></div>
    <div class="wbs-mod-grp${idle}" data-title="NAME">
      <span class="cdc-screen" data-cdc-name role="button" tabindex="0" title="${escapeMarkup(`${link.name || 'no label'}: click to type a label`)}">${dotName(link.name || ' ', COLUMNS, '', 'yellow')}</span>
    </div>
    <div class="wbs-mod-grp${idle}" data-title="SEND">
      <span class="cdc-screen" data-cdc-src role="button" tabindex="0" title="${escapeMarkup(transmit.src ? `${transmit.src}: click to pick the flow to send` : 'Pick the flow to send')}">${dotName(inName, COLUMNS, '', transmitStats.live ? 'green' : 'red')}</span>
      <span class="cdc-screen" data-cdc-to role="button" tabindex="0" title="${escapeMarkup(`TO ${to}: HOST:PORT (RTP) or HTTPS://HOST:PORT/MOUNT (a streaming server); click to type`)}">${two(to, transmitStats.live ? 'green' : 'red')}</span>
      <span class="cdc-screen" data-cdc-fmt role="button" tabindex="0" title="${escapeMarkup(`${formatText} kb/s over ${transmit.transport.toUpperCase()}: click to pick`)}">${dotName(formatText, COLUMNS, '', 'red')}</span>
      <div class="cdc-row"><i class="cdc-lamp ${transmitLamp}" title="${escapeMarkup(`${transmitTip}${transmitStats.live ? `, ${transmitStats.kbps_now} kb/s` : ''}`)}"></i>
        <button type="button" class="wbs-key${transmit.on ? ' active' : ''}" data-cdc-send aria-pressed="${transmit.on}" title="${escapeMarkup(transmit.on ? 'Sending: press to stop' : 'Send the input to the far end')}">SEND</button></div>
    </div>
    <div class="wbs-mod-grp${idle}" data-title="RECEIVE">
      <span class="cdc-screen" data-cdc-from role="button" tabindex="0" title="${escapeMarkup(`FROM ${fromText(link)}: PORT, GROUP:PORT, or an HTTP stream URL; click to type`)}">${two(fromText(link), receiveStats.live ? 'green' : 'red')}</span>
      <span class="cdc-screen" data-cdc-rxfmt role="button" tabindex="0" title="${escapeMarkup(`${receive.transport === 'http' ? 'HTTP: the codec is found by itself' : `${receiveFormat}: the codec it expects`}; JITTER ${receive.jitter_ms} ms (the buffer against the network's jitter, above one frame: more is safer and later). Click to pick either`)}">${dotName(receiveFormat, COLUMNS, '', 'red')}</span>
      <div class="cdc-row"><i class="cdc-lamp ${receiveLamp}" title="${escapeMarkup(receiveTip)}"></i>
        <button type="button" class="wbs-key${receive.on ? ' active' : ''}" data-cdc-receive aria-pressed="${receive.on}" title="${escapeMarkup(receive.on ? 'Receiving: press to stop' : 'Receive from the far end')}">RECEIVE</button></div>
    </div>
    <div class="wbs-mod-grp cdc-meter${idle}">${bars(link.n)}</div>
    <div class="wbs-mod-grp${idle}" data-title="OUT" title="${escapeMarkup(receiveTitle)}">${dotName(`LINK ${link.n}`, COLUMNS, '', receiveStats.live ? 'green' : 'red')}${extra.map((extraText) => `<span class="cdc-extra">${dotName(extraText, COLUMNS, '', 'red')}</span>`).join('')}</div>
    ${gstreamerMissing ? '<div class="wbs-mod-grp cdc-alarm"></div>' : ''}
    <div class="wbs-mod-does">CODEC LINK</div>
  </section>`;
}

/**
 * The view of the CODEC rack: it draws the modules, moves the meters and handles the clicks.
 *
 * Why: the XTM (Ward-Beck XTM console) shows this view under MOIP → CODEC.
 */
export class CodecView {
  private meters = new Map<string, Pod22Rack8>();

  constructor(private element: HTMLElement) {}

  /** Connects the view to the state, starts the polls while the view shows and draws the rack. */
  build(): this {
    codec.onChange(() => this.render());
    racks.onChange(() => this.render()); // a flow that goes or returns: GONE, or its name again
    codec.onLevels(() => this.levels());
    codec.watch(this.element);
    racks.watch(this.element); // The INPUT list needs the MXL (Media eXchange Layer) flows.
    this.render();
    this.element.addEventListener('click', (mouseEvent) => this.click(mouseEvent));
    this.element.addEventListener('keydown', (keyboardEvent) => { if ((keyboardEvent.key === 'Enter' || keyboardEvent.key === ' ') && (keyboardEvent.target as HTMLElement).matches('[role="button"]')) this.click(keyboardEvent); });
    registerApiHover((element) => this.apiOf(element));
    return this;
  }

  /** Draws all modules again. It does nothing while a dot menu or keyboard is open. Why: it would close them. */
  private render(): void {
    if (document.querySelector('.dm-menu, .dm-kbd')) return;
    this.element.innerHTML = `<div class="wbs-bay ir-bay cdc-bay">${codec.state.links.map(linkHtml).join('')}</div>`;
    this.meters = new Map([...this.element.querySelectorAll<HTMLElement>('[data-cdc-bars]')].map((barsElement) => [barsElement.dataset.cdcBars!, new Pod22Rack8(barsElement, 8, true)]));
    this.element.querySelectorAll('.cdc-alarm').forEach((alarm) => setDotAlarm(alarm, `NO GSTREAMER: ${codec.state.gstreamer.missing.join(', ')}`, COLUMNS));
    this.levels();
  }

  /** Moves the meters to the levels of the last poll. Why: a side that is not live shows no level (−120). */
  private levels(): void {
    const side = (on: boolean, levels: number[]) => [0, 1].map((channel) => (on ? levels[channel] ?? -120 : -120));
    for (const link of codec.state.links) {
      const transmitStats = link.tx.stats, receiveStats = link.rx.stats;
      const levels = [...side(transmitStats.live, transmitStats.dbfs), ...side(receiveStats.live, receiveStats.dbfs)];
      this.meters.get(String(link.n))?.render(transmitStats.live || receiveStats.live ? { peak: levels, rms: levels } : null);
    }
  }

  /** Opens a dot menu from `anchor`, or closes it when it is open from there. Why: every screen list works alike. */
  private menu(mouseEvent: Event, anchor: HTMLElement, choices: DotChoice[], now: string, pick: (value: string) => void, label: string): void {
    mouseEvent.preventDefault();
    if (dotMenuOpenFrom(anchor)) { closeDotMenu(); return; }
    openDotMenu(anchor, choices, now, pick, undefined, label);
  }

  /** Handles a click (or Enter / Space) on a module. Why: one listener serves all modules, after each drawing. */
  private click(mouseEvent: Event): void {
    const target = mouseEvent.target as HTMLElement;
    const module = target.closest<HTMLElement>('[data-cdc]');
    if (!codec.online || !module) return;
    const linkNumber = +module.dataset.cdc!, link = codec.state.links[linkNumber - 1]!;
    const at = (selector: string) => target.closest<HTMLElement>(selector);
    if (at('[data-cdc-send]')) { codec.set({ link: linkNumber, tx: { on: !link.tx.on } }); return; }
    if (at('[data-cdc-receive]')) { codec.set({ link: linkNumber, rx: { on: !link.rx.on } }); return; }
    if (at('[data-cdc-name]')) { openDotKeyboard({ title: `M429 LINK ${linkNumber} NAME`, value: link.name, maximum: 8, done: (value) => codec.set({ link: linkNumber, name: value }) }); return; }
    if (at('[data-cdc-to]')) {
      openDotKeyboard({ title: `LINK ${linkNumber} TO: HOST:PORT OR HTTPS://HOST:PORT/MOUNT`, value: toText(link).toUpperCase(), maximum: 64, done: (typed) => {
        const transmit = parseTo(typed);
        if (transmit) codec.set({ link: linkNumber, tx: transmit }); else { codec.refused[linkNumber] = `TO: ${typed} is not HOST:PORT or HTTPS://HOST:PORT/MOUNT`; this.render(); }
      } });
      return;
    }
    if (at('[data-cdc-from]')) {
      openDotKeyboard({ title: `LINK ${linkNumber} FROM: PORT, GROUP:PORT OR HTTP://…`, value: fromText(link), maximum: 96, done: (typed) => {
        const receive = parseFrom(typed);
        if (receive) codec.set({ link: linkNumber, rx: receive });
      } });
      return;
    }
    const sourceKey = at('[data-cdc-src]');
    if (sourceKey) {
      // No CODEC LINK flows in the list: a link's own receive sent back out makes a loop.
      const choices: DotChoice[] = [{ value: '', label: 'NO INPUT' }, ...racks.flows
        .filter((flow) => !flow.id.startsWith('wbs-codec-rx') && flow.rate === 48000)
        .map((flow) => ({ value: flow.id, label: `${flow.label || flow.id}${flow.channels ? ` (${flow.channels})` : ''}`, title: flow.id }))];
      this.menu(mouseEvent, sourceKey, heldPick('codec-link', choices, link.tx.src, ''), link.tx.src, (flowId) => codec.set({ link: linkNumber, tx: { src: flowId } }), `LINK ${linkNumber} input`);
      return;
    }
    const formatKey = at('[data-cdc-fmt]');
    if (formatKey) {
      const choices: DotChoice[] = (['opus', 'mp3', 'aac', 'ac3'] as const).flatMap((codecName) => codec.state.kbps
        .filter((rate) => (codecName === 'opus' ? rate <= 256 : rate >= 64))
        .map((rate) => ({ value: `${codecName} ${rate}`, label: `${codecName.toUpperCase()} ${rate}`, title: `${codecName.toUpperCase()} at ${rate} kb/s` })));
      // AC-3: then its dialnorm, 1–31 (ATSC (Advanced Television Systems Committee) A/52 5.4.2.8); it must equal the loudness of what is sent (A/53, A/85 7.3)
      // FIXED keeps the number; AGILE (A/85 7.5) starts from it and follows the M437 PROGRAMME loudness of the input
      const dialnormChoices: DotChoice[] = link.tx.codec === 'ac3' ? [
        { value: 'mode fixed', label: 'DIALNORM FIXED', title: 'FIXED (A/85 7.3): the dialnorm set here' },
        { value: 'mode agile', label: 'DIALNORM AGILE', title: 'AGILE (A/85 7.5): it follows the PROGRAMME loudness of the input, when out of ±2 dB' },
        // PRESET (A/85 7.4): four dialnorms loaded ahead; automation (or a LOGIC block) switches them; DIALNORM n then sets the one in use
        ...(['A', 'B', 'C', 'D'] as const).map((preset, presetIndex) => ({
          value: `preset ${preset}`, label: `PRESET ${preset} ${link.tx.presets?.[presetIndex] ?? ''}`.trim(), title: `PRESET ${preset} (A/85 7.4): dialnorm ${link.tx.presets?.[presetIndex] ?? '?'}; DIALNORM n then sets it` })),
        ...Array.from({ length: 31 }, (_, offset) => 31 - offset).map((dialnorm) => ({
          value: `dn ${dialnorm}`, label: `DIALNORM ${dialnorm}`, title: `dialnorm ${dialnorm}: the content is at −${dialnorm} LKFS${dialnorm === 24 ? ' (A/85 target)' : ''}` }))] : [];
      this.menu(mouseEvent, formatKey, [...choices, ...dialnormChoices], `${link.tx.codec} ${link.tx.kbps}`, (picked) => {
        const [kind, setting] = picked.split(' ');
        codec.set({ link: linkNumber, tx: kind === 'dn' ? { dialnorm: +setting! } : kind === 'mode' ? { dialmode: setting as 'fixed' | 'agile' } : kind === 'preset' ? { preset: setting as 'A' } : { codec: kind as CodecName, kbps: +setting! } });
      }, `LINK ${linkNumber} format`);
      return;
    }
    const receiveFormat = at('[data-cdc-rxfmt]');
    if (receiveFormat) {
      // One list: the codec it expects (RTP only; HTTP finds it by itself), then the JITTER steps.
      const codecs: DotChoice[] = link.rx.transport === 'rtp' ? (['opus', 'mp3', 'aac', 'ac3'] as const).map((codecName) => ({ value: codecName, label: codecName.toUpperCase() })) : [];
      const jitters: DotChoice[] = JITTERS.map((jitter) => ({ value: `j${jitter}`, label: `JITTER ${jitter} MS`, title: `The jitter buffer: ${jitter} ms above one frame` }));
      this.menu(mouseEvent, receiveFormat, [...codecs, ...jitters], link.rx.transport === 'rtp' ? link.rx.codec : `j${link.rx.jitter_ms}`, (choice) =>
        codec.set({ link: linkNumber, rx: choice.startsWith('j') ? { jitter_ms: +choice.slice(1) } : { codec: choice as CodecName } }), `LINK ${linkNumber} receive format`);
    }
  }

  /** Gives the API call of the control under the pointer (null: not one of this rack). Why: the API hover. */
  private apiOf(element: Element): ApiTarget | null {
    if (!this.element.contains(element)) return null;
    const target = element as HTMLElement, moduleElement = target.closest<HTMLElement>('[data-cdc]');
    if (!moduleElement) return null;
    const linkNumber = +moduleElement.dataset.cdc!, link = codec.state.links[linkNumber - 1]!, linkIndex = linkNumber - 1;
    const module = `M429 CODEC LINK ${linkNumber}`, does = 'MP3 / AAC / Opus to and from one far address';
    const post = (control: string, value: string, range: string, body: Record<string, unknown>, read: string): ApiTarget =>
      ({ module, does, control, value, range, method: 'POST', path: '/api/codec', body: { link: linkNumber, ...body }, read: `/api/codec → .links[${linkIndex}].${read}` });
    const dataset = target.dataset ?? {};
    if (dataset.cdcSend !== undefined) return post('SEND', String(link.tx.on), 'true | false', { tx: { on: !link.tx.on } }, 'tx.on');
    if (dataset.cdcReceive !== undefined) return post('RECEIVE', String(link.rx.on), 'true | false', { rx: { on: !link.rx.on } }, 'rx.on');
    if (dataset.cdcName !== undefined) return post('NAME', link.name, 'up to 8 characters', { name: link.name }, 'name');
    if (dataset.cdcSrc !== undefined) return post('INPUT', link.tx.src || 'nothing', 'a 48 kHz flow id', { tx: { src: link.tx.src || '<flow id>' } }, 'tx.src');
    if (dataset.cdcTo !== undefined) return post('TO', toText(link) || 'nothing', 'rtp: host, port · http: host, port, mount, password, tls', { tx: { transport: link.tx.transport, host: link.tx.host || '<far end>', port: link.tx.port } }, 'tx.host');
    if (dataset.cdcFmt !== undefined) return post('FORMAT', `${link.tx.codec} ${link.tx.kbps}`, `opus | mp3 | aac | ac3; ${codec.state.kbps.join(', ')} kb/s; dialnorm 1 … 31, fixed | preset A … D | agile`, { tx: { codec: link.tx.codec, kbps: link.tx.kbps, dialnorm: link.tx.dialnorm, dialmode: link.tx.dialmode, preset: link.tx.preset ?? null } }, 'tx.codec');
    if (dataset.cdcFrom !== undefined) return post('FROM', fromText(link), 'rtp: port 1024 … 65535, group · http: url', { rx: { transport: link.rx.transport, port: link.rx.port } }, 'rx.port');
    if (dataset.cdcRxfmt !== undefined) return post('RECEIVE FORMAT, JITTER', `${link.rx.codec}, ${link.rx.jitter_ms} ms`, 'opus | mp3 | aac | ac3; 20 … 2000 ms', { rx: { codec: link.rx.codec, jitter_ms: link.rx.jitter_ms } }, 'rx.codec');
    return null;
  }
}
