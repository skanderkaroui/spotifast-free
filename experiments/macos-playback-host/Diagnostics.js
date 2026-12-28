// Injected at document start in every frame of the hidden web player.
//
// Spotifast controls the page through open.spotify.com's own Spotify
// Connect endpoints, the same requests the web player sends for its own
// buttons (REA, vendor~web-player: _sendPlayerCommand, _generatePlayOptions,
// _register). They go out from inside the page with the page's own
// sign-in headers, which never leave the page. The page still plays every
// song and every ad itself; nothing is skipped, muted or blocked.
//
// Reported to Spotifast: media element events, now-playing metadata from
// the Media Session, Spotify's playback state from Connect, ads, page
// errors, and which key systems the page asks for.
(() => {
  const post = (event, detail) => {
    try {
      window.webkit.messageHandlers.probe.postMessage(
        JSON.stringify({ event, origin: location.origin, ...detail }));
    } catch (_) {}
  };
  const text = (value) => String(value?.message ?? value).slice(0, 300);
  const spotifyPage = location.origin === 'https://open.spotify.com' && window.top === window;

  // Spotify's code page has one box per digit, and each box keeps only the
  // last character put into it (REA, accounts.spotify.com authn-web chunk
  // 39: onChange takes value.slice(-1); only onPaste fills every box).
  // macOS fills a code from Messages or Mail into the focused box whole, so
  // only its last digit stayed. Such a fill reaches the page as the paste it
  // handles, before Spotify's own handler sees it.
  if (location.origin === 'https://accounts.spotify.com') {
    addEventListener('input', (event) => {
      const box = event.target;
      if (box?.getAttribute?.('autocomplete') !== 'one-time-code') return;
      const digits = String(box.value ?? '').replace(/\D/g, '');
      if (digits.length < 2) return;
      event.stopImmediatePropagation();
      const code = digits.slice(-6);
      try {
        const clipboardData = new DataTransfer();
        clipboardData.setData('text/plain', code);
        box.dispatchEvent(new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true }));
      } catch (error) {
        post('page-error', { message: `code fill: ${text(error)}` });
      }
    }, true);
  }

  addEventListener('error', (e) => post('page-error', { message: text(e.error ?? e.message) }));
  addEventListener('unhandledrejection', (e) => post('page-rejection', { message: text(e.reason) }));
  for (const level of ['error', 'warn']) {
    const original = console[level];
    console[level] = function (...args) {
      post(`console-${level}`, { message: args.map(text).join(' ').slice(0, 300) });
      return original.apply(this, args);
    };
  }

  const mediaEvents = ['play', 'playing', 'pause', 'ended', 'error', 'waiting', 'stalled', 'encrypted', 'waitingforkey', 'webkitneedkey', 'seeked', 'durationchange'];
  const report = (e) => {
    const el = e.target;
    if (!(el instanceof HTMLMediaElement)) return;
    // Spotify's Canvas clips are muted, looping videos beside the song (REA:
    // playTracks(..., {muted:true, loop:true})). They are never what is
    // heard, so their 7 s loops must not stand in for the song's progress.
    if (el.muted || el.loop) return;
    post('media', {
      type: e.type,
      positionMs: Math.round(el.currentTime * 1000),
      durationMs: Number.isFinite(el.duration) ? Math.round(el.duration * 1000) : null,
      mediaError: el.error ? el.error.code : null,
      initDataType: e.initDataType ?? null,
    });
  };
  for (const type of mediaEvents) addEventListener(type, report, true);
  // Players often keep their media element out of the document, where
  // window listeners never see its events. Watch every element as it is made.
  const watched = new WeakSet();
  const watch = (el) => {
    if (watched.has(el)) return el;
    watched.add(el);
    for (const type of mediaEvents) el.addEventListener(type, report);
    return el;
  };
  const createElement = Document.prototype.createElement;
  Document.prototype.createElement = function (name, ...rest) {
    const el = createElement.call(this, name, ...rest);
    return el instanceof HTMLMediaElement ? watch(el) : el;
  };
  if (window.Audio) {
    window.Audio = new Proxy(window.Audio, { construct: (target, args) => watch(new target(...args)) });
  }

  // Safari's prefixed API. Spotify's player uses it when WebKitMediaKeys exists.
  if (typeof WebKitMediaKeys === 'function') {
    window.WebKitMediaKeys = new Proxy(WebKitMediaKeys, {
      construct(target, args) {
        post('key-system', { keySystem: String(args[0]), api: 'webkit-prefixed', granted: true });
        return new target(...args);
      },
    });
  }

  // Now-playing metadata as Spotify publishes it to the Media Session (the
  // same data macOS shows in Control Center). Spotify's handlers are kept
  // so media keys keep working.
  // Set once Connect is wired up below.
  let refreshSoon = () => {};
  const reportNowPlaying = (value) => {
    const art = [...(value.artwork ?? [])]
      .sort((a, b) => parseInt(b.sizes) - parseInt(a.sizes))
      .map((image) => image.src);
    post('now-playing', { title: value.title, artist: value.artist, album: value.album, art });
    // A new song: read Spotify's state for its URI and details now rather
    // than at the next poll.
    refreshSoon();
  };
  const session = navigator.mediaSession;
  if (session) {
    const handlers = {};
    window.__spotifastMediaSession = (action, details) => {
      const handler = handlers[action];
      if (!handler) return post('control', { action, handled: false });
      handler({ action, ...details });
      post('control', { action, handled: true });
    };
    const setActionHandler = session.setActionHandler.bind(session);
    session.setActionHandler = (action, handler) => {
      handlers[action] = handler;
      return setActionHandler(action, handler);
    };
    const proto = Object.getPrototypeOf(session);
    const metadata = Object.getOwnPropertyDescriptor(proto, 'metadata');
    if (metadata?.set) {
      Object.defineProperty(session, 'metadata', {
        get() { return metadata.get.call(session); },
        set(value) {
          metadata.set.call(session, value);
          if (value) reportNowPlaying(value);
        },
      });
    }
  }

  // ---- Spotify Connect, from inside the page ------------------------------

  const pageFetch = window.fetch?.bind(window);
  const connect = { auth: null, device: null, target: null, prefix: null, host: null, license: '' };
  // The page's own requests to Spotify's API host carry its sign-in, and
  // its device registration names this player's Connect device id: the
  // web player makes a new random id each load (REA: randomizeId:!0) and
  // registers it with PUT .../connect-state/v1/devices/hobs_<id>
  // (REA: _register) or POST .../track-playback/v1/devices.
  const learn = (rawUrl, readHeader) => {
    try {
      const url = new URL(rawUrl, location.href);
      if (!/spclient(\.wg)?\.spotify\.com$/.test(url.hostname)) return;
      const authorization = readHeader('authorization');
      if (authorization) {
        // Not every request carries the client token; keep the last one.
        connect.auth = { authorization, clientToken: readHeader('client-token') ?? connect.auth?.clientToken ?? null };
        connect.host = url.host;
      }
      // The web player's request builder adds these to every spclient call
      // (REA: setGlobalRequestHeaders([["App-Platform", ...],
      // ["Spotify-App-Version", ...]])). Some services, color-lyrics among
      // them, answer 400 without them.
      const platform = readHeader('app-platform');
      const version = readHeader('spotify-app-version');
      if (platform) connect.appPlatform = platform;
      if (version) connect.appVersion = version;
      // "hobs_" plus the id, cut to 40 characters (REA: er=/^(...{1,40})/),
      // so this is the start of the id. The player's own state reports
      // (PUT .../track-playback/v1/devices/<id>/state) carry the whole id.
      const registered = url.pathname.match(/\/connect-state\/v1\/devices\/hobs_([A-Za-z0-9]+)$/);
      if (registered) connect.prefix = registered[1];
      const playing = url.pathname.match(/\/track-playback\/v1\/devices\/([A-Za-z0-9]+)\/state$/);
      if (playing) {
        connect.device = playing[1];
        connect.prefix = connect.prefix ?? playing[1];
      }
    } catch (_) {}
  };
  if (spotifyPage && pageFetch) {
    window.fetch = function (input, init) {
      const headers = new Headers(init?.headers ?? (typeof input === 'string' ? undefined : input.headers));
      learn(typeof input === 'string' ? input : input.url, (name) => headers.get(name));
      return pageFetch.apply(this, arguments);
    };
    const open = XMLHttpRequest.prototype.open;
    const setHeader = XMLHttpRequest.prototype.setRequestHeader;
    const send = XMLHttpRequest.prototype.send;
    XMLHttpRequest.prototype.open = function (method, url, ...rest) {
      this.__spotifastUrl = String(url);
      this.__spotifastHeaders = {};
      return open.call(this, method, url, ...rest);
    };
    XMLHttpRequest.prototype.setRequestHeader = function (name, value) {
      if (this.__spotifastHeaders) this.__spotifastHeaders[String(name).toLowerCase()] = String(value);
      return setHeader.call(this, name, value);
    };
    XMLHttpRequest.prototype.send = function (...args) {
      if (this.__spotifastUrl) learn(this.__spotifastUrl, (name) => this.__spotifastHeaders?.[name] ?? null);
      return send.apply(this, args);
    };
  }
  // Acknowledgements of this page's commands, as Spotify's dealer
  // connection delivers them: a cluster update naming the command's ack_id
  // (REA: _onClusterMessage -> trackCommandAcknowledged). Spotify's player
  // waits up to 30 s for one (REA: trackAcknowledgementRequired). This page
  // waits 3.4 s at most, then sends the next press anyway, so a lost ack
  // never holds the buttons for half a minute.
  const ACK_TIMEOUT_MS = 3400;
  const acked = new Set();
  const ackWaiters = new Map();
  const acknowledge = (id) => {
    const waiter = ackWaiters.get(id);
    if (waiter) {
      ackWaiters.delete(id);
      waiter();
    } else {
      acked.add(id);
      setTimeout(() => acked.delete(id), ACK_TIMEOUT_MS);
    }
  };
  const acknowledged = (id) => new Promise((resolve) => {
    if (acked.delete(id)) return resolve(true);
    const timer = setTimeout(() => { ackWaiters.delete(id); resolve(false); }, ACK_TIMEOUT_MS);
    ackWaiters.set(id, () => { clearTimeout(timer); resolve(true); });
  });
  const PageSocket = spotifyPage ? window.WebSocket : null;
  if (PageSocket) {
    window.WebSocket = function (...args) {
      const socket = new PageSocket(...args);
      socket.addEventListener('message', (message) => {
        if (typeof message.data !== 'string' || !message.data.includes('ack_id')) return;
        try {
          const id = JSON.parse(message.data).payloads?.[0]?.ack_id;
          if (id) acknowledge(id);
        } catch (_) {}
      });
      return socket;
    };
    window.WebSocket.prototype = PageSocket.prototype;
    Object.setPrototypeOf(window.WebSocket, PageSocket);
  }
  const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const ready = async (ms = 20000) => {
    const end = Date.now() + ms;
    while (Date.now() < end) {
      if (connect.auth && connect.prefix && !connect.device) await readState().catch(() => {});
      if (connect.auth && connect.device) return true;
      await sleep(300);
    }
    return false;
  };
  const headers = () => {
    const h = { authorization: connect.auth.authorization, 'content-type': 'application/json' };
    if (connect.auth.clientToken) h['client-token'] = connect.auth.clientToken;
    if (connect.appPlatform) h['app-platform'] = connect.appPlatform;
    if (connect.appVersion) h['spotify-app-version'] = connect.appVersion;
    return h;
  };
  const base = () => `https://${connect.host}/connect-state/v1`;
  // Where this account plays: this page's own device, or the one the user
  // moved playback to. Every command goes there, as the web player's do.
  const playsOn = () => connect.target?.id ?? connect.device;
  const commandId = () => (crypto.randomUUID?.() ?? `${Date.now()}${Math.random()}`).replace(/[^a-f0-9]/gi, '').slice(0, 32);

  // One Connect player command to the chosen device. A rejected token
  // (the page renews it about hourly) is retried once with the renewed one.
  // A 404 or 410 means Spotify does not know this device under a live
  // connection. Spotify's own player answers that by reading the cluster
  // again (REA: _awaitResponseWithAck -> _fetchCluster): if the device is
  // still listed the command goes once more, and if it is gone the page
  // reports "device-lost" so the helper can reload it and register again.
  const send = async (endpoint, fields = {}) => {
    const to = playsOn();
    const body = JSON.stringify({ command: { endpoint, ...fields, logging_params: { command_id: commandId() } } });
    let retriedLost = false;
    for (let attempt = 0; attempt < 3; attempt += 1) {
      const used = connect.auth.authorization;
      if (to !== playsOn()) return 409;
      const response = await pageFetch(`${base()}/player/command/from/${connect.device}/to/${to}`,
        { method: 'POST', headers: headers(), body });
      if (response.status === 401 && attempt === 0) {
        const end = Date.now() + 5000;
        while (connect.auth.authorization === used && Date.now() < end) await sleep(200);
        continue;
      }
      // The other device went away; this page's own is not lost with it.
      if ((response.status === 404 || response.status === 410) && to !== connect.device) return response.status;
      if ((response.status === 404 || response.status === 410) && !retriedLost) {
        retriedLost = true;
        if (await deviceListed()) continue;
        throw Object.assign(new Error('device lost'), { lost: true, status: response.status });
      }
      // Accepted: hold the next command until Spotify's player has taken
      // this one, as Spotify's own player does. A pause and play sent back
      // to back otherwise reach the player in the wrong order.
      const ackId = response.status === 200 ? (await response.json?.().catch(() => null))?.ack_id : null;
      if (ackId) await acknowledged(ackId);
      return response.status;
    }
    return 404;
  };

  // Whether Spotify's cluster still lists this page's device.
  const deviceListed = async () => {
    try {
      const response = await pageFetch(`${base()}/cluster`, { headers: headers() });
      if (!response.ok) return false;
      const cluster = await response.json();
      return !!cluster.devices?.[connect.device];
    } catch (_) {
      return false;
    }
  };

  // Spotify's clock: the Mac's clock plus an offset measured against
  // melody/v1/time, as the web player does (REA: _handleResponse adds half
  // the round trip). Refreshed every few minutes.
  let clockOffset = null;
  let clockAt = 0;
  const serverNow = async () => {
    if (clockOffset === null || Date.now() - clockAt > 300000) {
      try {
        const sent = Date.now();
        const response = await pageFetch(`https://${connect.host}/melody/v1/time`, { headers: headers() });
        const body = response.ok ? await response.json() : null;
        if (typeof body?.timestamp === 'number') {
          clockOffset = body.timestamp + Math.round((Date.now() - sent) / 2) - Date.now();
          clockAt = Date.now();
        }
      } catch (_) {}
    }
    return Date.now() + (clockOffset ?? 0);
  };

  // Spotify's playback state for this account, as the web player reads it.
  const held = (reasons) => (reasons ?? []).some((reason) => !['not_paused', 'already_set'].includes(reason));
  const restrictionsOf = (r) => ({
    skipNext: held(r.disallow_skipping_next_reasons),
    skipPrev: held(r.disallow_skipping_prev_reasons),
    seek: held(r.disallow_seeking_reasons),
    shuffle: held(r.disallow_toggling_shuffle_reasons),
    repeat: held(r.disallow_toggling_repeat_context_reasons) && held(r.disallow_toggling_repeat_track_reasons),
    queue: held(r.disallow_add_to_queue_reasons),
    queueEdit: held(r.disallow_set_queue_reasons),
  });
  // Why Spotify would not move playback to a device, by the web player's own
  // rule (REA: _shouldDisallowTransfer), or null when it may. A Free account
  // moves between Free devices that are not phones; anything else needs
  // Premium.
  const transferRefusal = (cluster, device) => {
    const state = cluster.player_state;
    if (!device.can_play || !device.device_id || device.device_id === cluster.active_device_id) return 'unavailable';
    if (!state || byTestId('ad-controls') || state.restrictions?.disallow_transferring_playback_reasons?.length) return 'restricted';
    const active = cluster.devices?.[cluster.active_device_id];
    if (!active?.license) return 'restricted';
    if (active.license === 'tft' && (device.license !== 'tft' || device.device_type === 'SMARTPHONE')) return 'premium';
    const uri = state.track?.uri;
    if (uri) {
      const media = state.track.metadata?.['media.type'] || state.track.metadata?.track_player;
      const type = `${media && media !== 'mixed' ? media : 'audio'}/${uri.split(':')[1]}`;
      if (!(device.capabilities?.supported_types ?? []).includes(type)) return 'incompatible';
    }
    return null;
  };
  const deviceRow = (cluster, device) => ({
    id: device.device_id,
    name: device.name ?? '',
    type: String(device.device_type ?? 'unknown').toLowerCase(),
    local: device.device_id === connect.device,
    active: device.device_id === cluster.active_device_id,
    volume: device.capabilities?.disable_volume ? null : device.volume ?? null,
  });
  const readCluster = async () => {
    const response = await pageFetch(`${base()}/cluster`, { headers: headers() });
    return response.ok ? response.json() : null;
  };
  let lastState = '';
  // A slow poll must not replace a newer snapshot or a confirmed handoff.
  let nextRead = 0;
  let appliedRead = 0;
  const readState = async () => {
    if (!connect.auth || !connect.prefix) return;
    const read = ++nextRead;
    const cluster = await readCluster();
    if (!cluster || read <= appliedRead) return;
    appliedRead = read;
    connect.device = connect.device
      ?? Object.keys(cluster.devices ?? {}).find((id) => id.startsWith(connect.prefix)) ?? null;
    if (!connect.device) return;
    connect.license = cluster.devices?.[connect.device]?.license ?? connect.license;
    // Playback left the device the user moved it to: back to this page, or
    // on to one they chose elsewhere, which is not followed.
    if (connect.target && cluster.active_device_id !== connect.target.id) {
      connect.target = null;
      lastState = '';
      if (cluster.active_device_id !== connect.device) return post('state', { paused: true, on: null });
    }
    const player = cluster.player_state;
    if (!player || cluster.active_device_id !== playsOn()) return;
    // A poll can report playback without listing the active computer. Keep
    // its last known label, but always use the fresh player restrictions.
    const remote = connect.target && cluster.devices?.[connect.target.id];
    if (remote?.device_id === cluster.active_device_id) connect.target = deviceRow(cluster, remote);
    const options = player.options ?? {};
    const meta = player.track?.metadata ?? {};
    // Artists come as artist_name, artist_name:1, ... with matching uris.
    const artists = [];
    for (let i = 0; i < 20; i += 1) {
      const suffix = i ? `:${i}` : '';
      const name = meta[`artist_name${suffix}`];
      if (!name) break;
      artists.push({ name, uri: meta[`artist_uri${suffix}`] ?? null });
    }
    const state = {
      uri: player.track?.uri ?? null,
      contextUri: player.context_uri ?? null,
      title: meta.title ?? null,
      artists,
      album: meta.album_title ?? null,
      albumUri: meta.album_uri ?? null,
      art: meta.image_large_url ?? meta.image_url ?? null,
      artSmall: meta.image_small_url ?? meta.image_url ?? null,
      durationMs: Number(player.duration) || Number(meta.duration) || 0,
      shuffle: !!options.shuffling_context,
      repeat: options.repeating_track ? 'track' : options.repeating_context ? 'context' : 'off',
      paused: !!player.is_paused,
      // Spotify's live restrictions: a control is held while its reason
      // list is non-empty (REA: restrictions -> canSkipNext etc.). Reasons
      // that describe the current state, not a hold, are ignored.
      restrictions: restrictionsOf(player.restrictions ?? {}),
      // Spotify's upcoming songs, in order (REA: next_tracks feeds the web
      // player's queue view). Delimiters and hidden items are not songs.
      upcoming: (player.next_tracks ?? [])
        .filter((track) => track.uri?.startsWith('spotify:') && track.uri !== 'spotify:delimiter'
          && track.metadata?.hidden !== 'true')
        .slice(0, 50)
        .map((track) => track.uri),
      // The other device that plays, if the user moved playback there.
      on: connect.target,
    };
    const key = JSON.stringify(state);
    if (key !== lastState) {
      lastState = key;
      // Spotify's own player_state goes along unchanged, so Spotifast reads
      // it with the same tested types it checks against recorded responses
      // (src/connect_state.rs); the fields above are kept for older builds.
      post('state', { ...state, player: player });
    }
    // Position now: the state's position at its timestamp, moved on by the
    // time since, on Spotify's clock. The cluster's own timestamp is when
    // it last changed, not now; the page asks melody/v1/time for now and
    // keeps the offset (REA: _offsetPosition, getApproximate).
    const durationMs = Number(player.duration);
    const at = Number(player.position_as_of_timestamp);
    const elapsed = player.is_paused ? 0 : (await serverNow()) - Number(player.timestamp);
    if (read !== appliedRead) return;
    if (durationMs > 0 && Number.isFinite(at)) {
      const positionMs = Math.max(0, Math.min(durationMs, at + (Number.isFinite(elapsed) ? elapsed * (player.playback_speed || 1) : 0)));
      post('progress', { positionMs: Math.round(positionMs), durationMs });
    }
  };
  const refresh = () => { for (const wait of [400, 1500, 4000]) setTimeout(() => readState().catch(() => {}), wait); };
  refreshSoon = refresh;

  const repeatOptions = (mode) => ({
    off: { repeating_context: false, repeating_track: false },
    context: { repeating_context: true, repeating_track: false },
    track: { repeating_context: true, repeating_track: true },
  }[mode]);

  // Spotifast's commands, as the web player's own Connect requests (REA:
  // play -> context + options.skip_to/seek_to/initially_paused and
  // player_options_override; seek_to {value}; set_shuffling_context
  // {value}; set_options {repeating_*}; add_to_queue {track}).
  const actions = {
    play: (args) => {
      const options = { license: connect.license };
      if (args.trackUri || Number.isInteger(args.trackIndex)) {
        options.skip_to = { track_uri: args.trackUri ?? undefined, track_index: args.trackIndex ?? undefined };
      }
      if (args.positionMs > 0) options.seek_to = args.positionMs;
      if (args.paused) options.initially_paused = true;
      const override = {};
      if (typeof args.shuffle === 'boolean') override.shuffling_context = args.shuffle;
      if (args.repeat) Object.assign(override, repeatOptions(args.repeat));
      if (Object.keys(override).length) options.player_options_override = override;
      // A list of songs plays as one page of tracks (REA: playPages), under
      // the playlist or album it came from when there is one.
      const uri = args.contextUri ?? 'spotify:internal:harmony-play-tracks';
      const context = { uri, url: `context://${uri}`, metadata: {} };
      if (args.tracks?.length) context.pages = [{ tracks: args.tracks.map((track) => ({ uri: track })) }];
      return send('play', {
        context,
        options,
        play_origin: { feature_identifier: 'harmony', feature_version: 'spotifast' },
      });
    },
    pause: () => send('pause'),
    resume: () => send('resume'),
    next: () => send('skip_next'),
    previous: () => send('skip_prev'),
    seek: (args) => send('seek_to', { value: Math.max(0, Math.round(args.positionMs ?? 0)) }),
    shuffle: (args) => send('set_shuffling_context', { value: !!args.on }),
    repeat: (args) => send('set_options', repeatOptions(args.mode) ?? repeatOptions('off')),
    queue: (args) => send('add_to_queue', { track: { uri: args.uri, metadata: { is_queued: 'true' }, provider: 'queue' } }),
    // Reorders, removes or inserts songs in the queue, as open.spotify.com's
    // queue view does (REA: _setQueueNext -> set_queue with the player's own
    // next_tracks, prev_tracks and queue_revision). `before` is the queued
    // songs Spotifast showed and `after` what they should become. Only those
    // rows change: a song queued elsewhere meanwhile and everything the
    // playlist brings stay as Spotify has them, a shown song that started
    // meanwhile is not queued again, and Spotify checks the revision.
    setQueue: async (args) => {
      const response = await pageFetch(`${base()}/cluster`, { headers: headers() });
      if (!response.ok) return response.status;
      const cluster = await response.json();
      const player = cluster.player_state;
      if (!player || cluster.active_device_id !== playsOn()) return 409;
      if (held(player.restrictions?.disallow_set_queue_reasons)) return 403;
      const isQueued = (track) => track.provider === 'queue' || track.metadata?.is_queued === 'true';
      const take = (list, uri) => {
        const at = list.findIndex((track) => track.uri === uri);
        return at < 0 ? null : list.splice(at, 1)[0];
      };
      const next = player.next_tracks ?? [];
      const others = next.filter(isQueued);
      const shown = (args.before ?? []).map((uri) => take(others, uri)).filter(Boolean);
      const known = (args.before ?? []).map((uri) => ({ uri }));
      const kept = (args.after ?? []).map((uri) => {
        if (take(known, uri)) return take(shown, uri);
        return { uri, metadata: { is_queued: 'true' }, provider: 'queue' };
      }).filter(Boolean);
      return send('set_queue', {
        next_tracks: [...kept, ...others, ...next.filter((track) => !isQueued(track))],
        prev_tracks: player.prev_tracks ?? [],
        queue_revision: player.queue_revision,
      });
    },
    // Volume, as open.spotify.com sends it to a player: PUT
    // .../connect/volume/from/<id>/to/<id> with 0..65535 (REA:
    // _sendConnectCommand("volume")). Tested live: accepted and applied.
    volume: async (args) => {
      const volume = Math.max(0, Math.min(65535, Math.round(args.volume ?? 65535)));
      const response = await pageFetch(`${base()}/connect/volume/from/${connect.device}/to/${playsOn()}`,
        { method: 'PUT', headers: headers(), body: JSON.stringify({ volume }) });
      return response.status;
    },
    // Moves playback, with its song, place and queue, to another of the
    // account's devices, or back here ("local"), as the web player's device
    // picker does (REA: POST connect/transfer/from/<id>/to/<id>). Followed
    // only once Spotify's own state names the new device.
    transfer: async (args) => {
      const cluster = await readCluster();
      const wanted = args.device === 'local' ? connect.device : args.device;
      const device = cluster?.devices?.[wanted];
      if (!wanted || device?.device_id !== wanted) return 404;
      if (cluster.active_device_id !== wanted) {
        if (transferRefusal(cluster, device)) return 403;
        const response = await pageFetch(`${base()}/connect/transfer/from/${connect.device}/to/${wanted}`, {
          method: 'POST',
          headers: headers(),
          body: JSON.stringify({ transfer_options: { restore_paused: 'restore' }, command_id: commandId() }),
        });
        if (!response.ok) return response.status;
        let moved = false;
        for (let tries = 0; tries < 10 && !moved; tries += 1) {
          await sleep(400);
          moved = (await readCluster())?.active_device_id === wanted;
        }
        // Tested live: a web player that has not played since it opened
        // answers 200 and never takes the song.
        if (!moved) throw Object.assign(new Error('not taken'), { notTaken: true, status: 504 });
      }
      appliedRead = ++nextRead;
      connect.target = wanted === connect.device ? null : { ...deviceRow(cluster, device), active: true };
      lastState = '';
      return 200;
    },
    // Radio, as open.spotify.com's "Go to radio": ask which playlist Spotify
    // builds for the seed (REA: inspiredby-mix/v2/seed_to_playlist), then
    // play it. Tested live on a Free account.
    radio: async (args) => {
      // The web player puts the URI in the path as is (REA: withPath
      // `/seed_to_playlist/${t}`); only Spotify URI characters are allowed.
      if (!/^spotify:(track|album|artist|playlist):[A-Za-z0-9]+$/.test(args.seed ?? '')) return 400;
      const seed = await pageFetch(
        `https://spclient.wg.spotify.com/inspiredby-mix/v2/seed_to_playlist/${args.seed}?response-format=json`,
        { headers: headers() });
      const station = seed.ok ? (await seed.json())?.mediaItems?.[0]?.uri : null;
      if (!station) return seed.ok ? 404 : seed.status;
      post('radio', { seed: args.seed, station });
      return actions.play({ contextUri: station });
    },
  };
  // Set from Spotify's top bar by reportAccount below.
  let account = null;

  // Spotifast's reads for a Free account (REA: the web player's own
  // pathfinder queries). Spotify answers the official Web API for the
  // page's sign-in with "rate limit exceeded" from the first request, but
  // its own player's API answers. The query goes out from inside the page,
  // with the page's sign-in, which never leaves it; only the answer does.
  const PATHFINDER = 'https://api-partner.spotify.com/pathfinder/v2/query';
  // The account's saved songs and albums, newest first, as the web player
  // reads its library (REA: collection-platform). Only this read is let
  // through besides pathfinder queries.
  const COLLECTION = 'https://spclient.wg.spotify.com/collection/v2/paging';
  // Playlist edits the web player makes on the playlist service rather than
  // pathfinder (REA: POST playlist/v2/playlist to create one,
  // .../playlist/<id>/changes for its name and description, and
  // .../user/<username>/rootlist/changes to list or unlist it in the
  // library). Only these three paths are let through, with ids checked.
  const PLAYLISTS = 'https://spclient.wg.spotify.com/playlist/v2';
  const playlistChangesUrl = (changes) => {
    // The helper hands JSON booleans over as numbers.
    if (changes.create === true || changes.create === 1) return `${PLAYLISTS}/playlist`;
    if (typeof changes.playlist === 'string' && /^[A-Za-z0-9]{22}$/.test(changes.playlist)) {
      return `${PLAYLISTS}/playlist/${changes.playlist}/changes`;
    }
    if (typeof changes.rootlist === 'string' && /^[A-Za-z0-9._-]{1,64}$/.test(changes.rootlist)) {
      return `${PLAYLISTS}/user/${encodeURIComponent(changes.rootlist)}/rootlist/changes`;
    }
    return null;
  };
  // A playlist cover, as the web player uploads one (REA: image-upload/v4
  // takes the JPEG with only the sign-in, no client token, and answers an
  // upload token; playlist/<id>/register-image turns that into the picture
  // the list's attributes then name). Answers the registered picture.
  const uploadPlaylistImage = async (id, image) => {
    if (typeof image.playlist !== 'string' || !/^[A-Za-z0-9]{22}$/.test(image.playlist) || typeof image.jpeg !== 'string') {
      return post('query', { id, status: 400, body: 'refused: not a playlist' });
    }
    try {
      const jpeg = Uint8Array.from(atob(image.jpeg), (c) => c.charCodeAt(0));
      const uploaded = await pageFetch('https://image-upload.spotify.com/v4/playlist', {
        method: 'POST',
        headers: { authorization: connect.auth.authorization, 'content-type': 'image/jpeg' },
        body: jpeg,
      });
      const token = await uploaded.text();
      if (uploaded.status !== 200) return post('query', { id, status: uploaded.status, body: token });
      const registered = await pageFetch(`${PLAYLISTS}/playlist/${image.playlist}/register-image`, {
        method: 'POST',
        headers: { ...headers(), accept: 'application/json' },
        body: JSON.stringify({ uploadToken: JSON.parse(token).uploadToken }),
      });
      return post('query', { id, status: registered.status, body: await registered.text() });
    } catch (error) {
      return post('query', { id, status: 0, how: 'network', message: text(error) });
    }
  };
  // Read-only GETs the web player itself makes, keyed by the field the app
  // asks with. Each turns the app's value into the exact URL, or refuses it
  // (null) when it is not a well-formed id. Nothing else is fetched by GET.
  const USERNAME = /^[A-Za-z0-9._-]{1,64}$/;
  // Profile privacy v2 uses a protobuf FieldMask. Both username and the
  // two allowed paths are short ASCII strings (single-byte lengths).
  const profilePrivacy = ({ username, field, enabled }) => {
    if (typeof username !== 'string' || !USERNAME.test(username)) return null;
    const string = (value) => [10, value.length, ...Array.from(value, (c) => c.charCodeAt(0))];
    const bytes = string(username);
    const write = field !== undefined;
    if (write) {
      if (!['show_follows', 'show_published_playlists'].includes(field) || ![true, false, 1, 0].includes(enabled)) return null;
      const mask = string(field);
      bytes.push(26, mask.length, ...mask, field === 'show_follows' ? 40 : 48, Number(enabled));
    }
    return {
      url: write
        ? `https://spclient.wg.spotify.com/profile-privacy/v2/store-settings`
        : `https://spclient.wg.spotify.com/profile-privacy/v2/read-settings`,
      body: Uint8Array.from(bytes),
    };
  };
  // The add/remove identifiers in the bundle both POST to /write.
  // Missing exclude means read only, never a default write.
  const tasteProfile = ({ username, uri, exclude }) => {
    if (typeof username !== 'string' || !USERNAME.test(username) || typeof uri !== 'string'
      || !/^spotify:(playlist|track):[A-Za-z0-9]{22}$/.test(uri)) return null;
    const write = exclude !== undefined;
    if (write && ![true, false, 1, 0].includes(exclude)) return null;
    return {
      url: write
        ? `https://spclient.wg.spotify.com/collection/v2/write`
        : `https://spclient.wg.spotify.com/collection/v2/contains`,
      body: { username, set: 'ignoreinrecs', items: [write && !exclude ? { uri, is_removed: true } : { uri }] },
    };
  };
  const getRoutes = {
    // Your Updates only reads. Closing the page must never reset the cursor.
    notifications: (cursor) => {
      if (typeof cursor !== 'string' || cursor.length > 4096) return null;
      const next = cursor ? `&cursor=${encodeURIComponent(cursor)}` : '';
      return `https://spclient.wg.spotify.com/gander/v2/GetNotifications?locale=&limit=20${next}`;
    },
    podcastChapters: (uri) => (typeof uri === 'string' && /^spotify:episode:[a-zA-Z0-9]{22}$/.test(uri)
      ? `${PLAYLISTS}/list/podcast-chapters/${encodeURIComponent(uri)}?decorate=revision%2Clength%2Cattributes%2Ctimestamp%2Cowner%2Ccapabilities`
      : null),
    podcastCharts: (uri) => {
      if (typeof uri !== 'string' || !/^spotify:podcastcharts:(?:regions|(?:region|categories):[a-z]{2}|chart:(?:(?:top|trending):[a-z]{2}|category:[a-z]{2}:[a-z_]+))$/.test(uri)) return null;
      const chart = uri.startsWith('spotify:podcastcharts:chart:') ? '&usePodcastV3Charts=true' : '';
      return `https://spclient.wg.spotify.com/podcast-charts-service/v2/charts/hubs?page_uri=${encodeURIComponent(uri)}${chart}&market=from_token`;
    },
    // The account's recently played contexts (REA: recently-played/v3).
    recentlyPlayed: (recent) => (recent && typeof recent === 'object' && USERNAME.test(recent.username ?? '')
      ? `https://spclient.wg.spotify.com/recently-played/v3/user/${encodeURIComponent(recent.username)}/recently-played?format=json&limit=${Number(recent.limit) || 50}&filter=default`
      : null),
    // The account's playlist list with its folders, as the sidebar reads it
    // (REA: GET playlist/v2/user/<username>/rootlist with these decorations).
    rootlist: (username) => (typeof username === 'string' && USERNAME.test(username)
      ? `${PLAYLISTS}/user/${encodeURIComponent(username)}/rootlist?decorate=revision,length,attributes,timestamp,owner,capabilities&bustCache=${Date.now()}`
      : null),
    // A song's lyrics, as the lyrics view reads them (REA: GET
    // color-lyrics/v2/track/<id>/image/<cover> with format=json and
    // vocalRemoval, where <cover> is the cover's own i.scdn.co URL,
    // encoded). A Free account may get them capped (capStatus).
    lyrics: (asked) => (asked
      && /^[A-Za-z0-9]{22}$/.test(asked.track ?? '')
      && /^https:\/\/i\.scdn\.co\/image\/[a-f0-9]{40}$/.test(asked.image ?? '')
      ? `https://spclient.wg.spotify.com/color-lyrics/v2/track/${asked.track}/image/${encodeURIComponent(asked.image)}?format=json&vocalRemoval=false&market=from_token`
      : null),
    // Who a user id is, for who added songs to a shared playlist (REA: the
    // profile view reads user-profile-view/v3/profile/<username>; with no
    // playlists, artists or episodes asked it is the name and picture). Read
    // as JSON, as Spotify's desktop client and librespot read it.
    publicProfile: (q) => {
      if (typeof q?.user !== 'string' || !USERNAME.test(q.user) || ['.', '..'].includes(q.user)) return null;
      const base = `https://spclient.wg.spotify.com/user-profile-view/v3/profile/${encodeURIComponent(q.user)}`;
      if (q.tab === 'profile') return `${base}?playlist_limit=10&artist_limit=10&episode_limit=10&market=from_token`;
      if (q.tab === 'playlists') return `${base}/playlists?offset=0&limit=200&market=from_token`;
      return ['followers', 'following'].includes(q.tab) ? `${base}/${q.tab}?market=from_token` : null;
    },
    profile: (username) => (typeof username === 'string' && USERNAME.test(username)
      ? `https://spclient.wg.spotify.com/user-profile-view/v3/profile/${encodeURIComponent(username)}?playlist_limit=0&artist_limit=0&episode_limit=0`
      : null),
  };
  const playlistPermission = ({ id, action, revision, level, username }) => {
    if (typeof id !== 'string' || !/^[A-Za-z0-9]{22}$/.test(id)) return null;
    const root = `https://spclient.wg.spotify.com/playlist-permission/v1/playlist/${id}`;
    const base = `${root}/permission/base`;
    if (action === 'invite') return {
      url: `${root}/permission-grant`, method: 'POST',
      body: JSON.stringify({ permission: { permissionLevel: 'CONTRIBUTOR' }, ttlMs: 604800000 }),
    };
    if (action === 'base') return { url: base, method: 'GET' };
    if (action === 'members') return { url: `${root}/permission/members`, method: 'GET' };
    const member = typeof username === 'string' && username && username !== '.' && username !== '..'
      ? `${root}/permission/member/user/${encodeURIComponent(username)}` : null;
    if (action === 'remove' && member) return { url: member, method: 'DELETE' };
    if (typeof revision !== 'string' || !revision) return null;
    const body = JSON.stringify({ revision, permissionLevel: level });
    if (action === 'setMember' && member && ['VIEWER', 'CONTRIBUTOR'].includes(level)) return { url: member, method: 'POST', body };
    if (action === 'setBase' && ['BLOCKED', 'VIEWER'].includes(level)) return { url: base, method: 'POST', body };
    return null;
  };
  window.__spotifastQuery = async (id, query) => {
    // A signed-out page has an anonymous token too; a read with it answers
    // an empty profile. Wait for Spotify's own sign-in marker instead.
    reportAccount();
    const end = Date.now() + 30000;
    while ((!connect.auth || account === null) && Date.now() < end) {
      await sleep(200);
      reportAccount();
    }
    if (account === 'signed-out') return post('query', { id, status: 0, how: 'signed-out' });
    if (!connect.auth || account !== 'signed-in') return post('query', { id, status: 0, how: 'not-ready' });
    if (query?.playlistImage) return uploadPlaylistImage(id, query.playlistImage);
    // The account's devices, for the device picker.
    if (query?.devices) {
      if (!(await ready())) return post('query', { id, status: 0, how: 'not-ready' });
      const cluster = await readCluster().catch(() => null);
      if (!cluster) return post('query', { id, status: 0, how: 'network' });
      const devices = Object.values(cluster.devices ?? {})
        .map((device) => ({ ...deviceRow(cluster, device), refused: transferRefusal(cluster, device) }));
      return post('query', { id, status: 200, body: JSON.stringify({ devices }) });
    }
    for (let attempt = 0; attempt < 2; attempt += 1) {
      const used = connect.auth.authorization;
      try {
        const route = Object.keys(getRoutes).find((key) => query?.[key] !== undefined);
        const getTarget = route ? getRoutes[route](query[route]) : null;
        if (route && !getTarget) return post('query', { id, status: 400, body: `refused: not a valid ${route}` });
        const changes = query?.playlistChanges;
        const changesTarget = changes && playlistChangesUrl(changes);
        if (changes && !changesTarget) return post('query', { id, status: 400, body: 'refused: not a playlist change' });
        const privacy = query?.profilePrivacy && profilePrivacy(query.profilePrivacy);
        if (query?.profilePrivacy && !privacy) return post('query', { id, status: 400, body: 'refused: invalid profile setting' });
        const taste = query?.taste && tasteProfile(query.taste);
        if (query?.taste && !taste) return post('query', { id, status: 400, body: 'refused: invalid taste item' });
        const extender = query?.playlistExtender;
        if (extender && (!/^spotify:playlist:[A-Za-z0-9]{22}$/.test(extender.playlistURI) || extender.numResults !== 20 || !Array.isArray(extender.trackSkipIDs) || extender.trackSkipIDs.length > 20 || !extender.trackSkipIDs.every(id => typeof id === 'string' && /^[A-Za-z0-9]{22}$/.test(id)))) {
          return post('query', { id, status: 400, body: 'refused: invalid playlist recommendations' });
        }
        const target = privacy?.url ?? taste?.url ?? getTarget ?? changesTarget ?? (extender ? 'https://spclient.wg.spotify.com/playlistextender/extendp/' : query?.collection ? COLLECTION : PATHFINDER);
        const body = taste ? taste.body : changes ? changes.body : extender ? { playlistURI: extender.playlistURI, trackSkipIDs: extender.trackSkipIDs, numResults: 20 } : query?.collection ? { ...query.collection } : query;
        const permission = query?.playlistPermission && playlistPermission(query.playlistPermission);
        if (query?.playlistPermission && !permission) return post('query', { id, status: 400, body: 'invalid permission' });
        const response = permission ? await pageFetch(permission.url, {
          headers: { ...headers(), accept: 'application/json' }, method: permission.method, body: permission.body,
        }) : await pageFetch(target, privacy
          ? { method: 'POST', headers: { ...headers(), 'content-type': 'application/x-protobuf' }, body: privacy.body }
          : getTarget
          ? { headers: { ...headers(), accept: 'application/json' } }
          : { method: 'POST', headers: { ...headers(), accept: 'application/json' }, body: JSON.stringify(body) });
        if (response.status === 401 && attempt === 0) {
          const renewed = Date.now() + 5000;
          while (connect.auth.authorization === used && Date.now() < renewed) await sleep(200);
          continue;
        }
        if (taste && query.taste.exclude !== undefined && response.ok) {
          return post('query', { id, status: response.status, body: '{}' });
        }
        if (privacy) {
          const bytes = response.ok ? Array.from(new Uint8Array(await response.arrayBuffer())) : [];
          return post('query', { id, status: response.status, body: JSON.stringify({ bytes }) });
        }
        const reply = await response.text();
        return post('query', { id, status: response.status, body: permission && !reply ? '{}' : reply });
      } catch (error) {
        return post('query', { id, status: 0, how: 'network', message: text(error) });
      }
    }
  };
  // Commands run one at a time, in the order pressed: each starts once the
  // one before it was acknowledged (or gave up), as Spotify's player sends.
  // A command stuck longer (a request that hangs, a wait for sign-in) holds
  // the next one only so long; then it goes, as it did before.
  const CHAIN_HOLD_MS = ACK_TIMEOUT_MS + 3000;
  let commandChain = Promise.resolve();
  window.__spotifastConnect = (action, args = {}) => {
    const turn = commandChain.then(() => runCommand(action, args));
    commandChain = Promise.race([turn.catch(() => {}), sleep(CHAIN_HOLD_MS)]);
    return turn;
  };
  const runCommand = async (action, args = {}) => {
    const run = actions[action];
    if (!run) return post('control', { action, handled: false, how: 'unknown-action' });
    // Signed out: the helper has shown Spotify's sign-in. Hold the command
    // until the page is signed in (up to ten minutes), then run it, so the
    // song the user picked starts once they are in.
    if (account === 'signed-out') {
      post('control', { action, handled: false, how: 'signing-in', waiting: true });
      const end = Date.now() + 600000;
      while (account !== 'signed-in' && Date.now() < end) await sleep(500);
    }
    if (!(await ready())) {
      return post('control', {
        action,
        handled: false,
        how: account === 'signed-out' ? 'not-signed-in' : connect.auth ? 'no-device' : 'not-signed-in',
      });
    }
    if (!connect.license) await readState().catch(() => {});
    try {
      const status = await run(args);
      post('control', { action, handled: status >= 200 && status < 300, status });
    } catch (error) {
      if (error?.notTaken) {
        post('control', { action, handled: false, how: 'not-taken', status: error.status });
      } else if (error?.lost) {
        post('control', { action, args, handled: false, how: 'device-lost', status: error.status });
      } else {
        post('control', { action, handled: false, how: 'network', message: text(error) });
      }
    }
    refresh();
  };

  // ---- Ads, read from Spotify's bar ---------------------------------------

  // REA (dwp-now-playing-bar, module 57591): while the playing item is an
  // ad, the bar renders "ad-controls" in place of "general-controls", in
  // both versions of its now-playing widget. Read-only.
  const byTestId = (id) => document.querySelector(`[data-testid="${id}"]`);
  const adLengthMs = () => {
    const max = Number(byTestId('playback-progressbar')?.querySelector('input[type="range"]')?.max);
    return Number.isFinite(max) && max > 0 ? max : null;
  };
  let adSince = null;
  const reportAd = () => {
    const now = !!byTestId('ad-controls');
    if (now && adSince === null) {
      adSince = Date.now();
      const title = byTestId('context-item-info-ad-title')?.textContent?.trim()
        ?? byTestId('context-item-info-title')?.textContent?.trim() ?? null;
      post('ad', { state: 'start', title, lengthMs: adLengthMs() });
    } else if (!now && adSince !== null) {
      post('ad', { state: 'end', playedMs: Date.now() - adSince });
      adSince = null;
      // The song may resume without Spotify publishing its metadata again;
      // report what is now playing so Spotifast leaves the ad.
      const metadata = navigator.mediaSession?.metadata;
      if (metadata) reportNowPlaying(metadata);
      lastState = '';
      refresh();
    }
  };

  // Whether this page is signed in to Spotify, from Spotify's own markers
  // (REA, web-player top bar: data-testid "login-button" while signed out,
  // "user-widget-link" once signed in). Reported when it settles and each
  // time it changes, so the helper can show its window for sign-in and
  // hide it again by itself.
  const reportAccount = () => {
    const now = byTestId('user-widget-link') ? 'signed-in'
      : byTestId('login-button') ? 'signed-out' : null;
    if (now && now !== account) {
      account = now;
      post('account', { state: now });
    }
  };

  if (spotifyPage) {
    setInterval(reportAd, 500);
    setInterval(reportAccount, 1000);
    // Spotify's state while something plays; commands also read it at once.
    setInterval(() => { if (document.querySelector('audio, video') || lastState) readState().catch(() => {}); }, 2000);
  }

  const request = navigator.requestMediaKeySystemAccess?.bind(navigator);
  if (request) {
    navigator.requestMediaKeySystemAccess = (keySystem, configs) =>
      request(keySystem, configs).then(
        (access) => { post('key-system', { keySystem, granted: true }); return access; },
        (error) => { post('key-system', { keySystem, granted: false, error: error?.name }); throw error; });
  }
})();
