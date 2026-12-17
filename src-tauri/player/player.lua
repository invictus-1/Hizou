-- Hizou's player controls: a small Dōga, drawn inside mpv so they never lag behind the video.
-- The host (src/player.rs) keeps the queue and the counts; this draws and passes on clicks.

local utils = require 'mp.utils'
local overlay = mp.create_osd_overlay('ass-events')

local C = { ink = 'e9efee', muted = 'a3b3b5', line = '45585d', accent = '3fd6b0', back = '0a1012', raised = '1a2629' }
local ICON = { back = '\u{E72B}', play = '\u{E768}', pause = '\u{E769}', next = '\u{E893}', prev = '\u{E892}', vol = '\u{E767}', mute = '\u{E74F}',
  full = '\u{E740}', window = '\u{E73F}', subs = '\u{ED1E}', audio = '\u{E8D6}', open = '\u{E8A7}', cross = '\u{E711}' }

local info = { title = '', plays = 0, o = 0, index = 1, total = 1, marks = {}, tabs = {}, tab = 1 }
local st = { w = 0, h = 0, s = 1, x = -1, y = -1, shown = false, drag = nil, toast = nil }
local zones, out = {}, {}
local thumbs = { map = {}, shown = nil, asked = nil, path = nil }
local hide_timer, toast_timer
local render

local function host(...) mp.commandv('script-message-to', 'main', ...) end
-- (In brackets: without a value mpv gives the default and, after it, why. That would go on into math.max and the like.)
local function num(p, d) return (mp.get_property_number(p, d)) end

---------------------------------------------------------------- drawing
local function bgr(c) return c:sub(5, 6) .. c:sub(3, 4) .. c:sub(1, 2) end

local function box(x, y, w, h, color, alpha)
  if w <= 0 or h <= 0 then return end
  out[#out + 1] = string.format('{\\an7\\pos(0,0)\\bord0\\shad0\\1c&H%s&\\1a&H%02X&\\p1}m %d %d l %d %d %d %d %d %d{\\p0}',
    bgr(color), alpha or 0, x, y, x + w, y, x + w, y + h, x, y + h)
end

local function dot(x, y, r, color)
  local k = r * 0.5523
  out[#out + 1] = string.format('{\\an7\\pos(%d,%d)\\bord0\\shad0\\1c&H%s&\\p4}m 0 %d b %d %d %d %d %d 0 b %d %d %d %d 0 %d b %d %d %d %d %d 0 b %d %d %d %d 0 %d{\\p0}',
    x, y, bgr(color), -r * 8, k * 8, -r * 8, r * 8, -k * 8, r * 8, r * 8, k * 8, k * 8, r * 8, r * 8, -k * 8, r * 8, -r * 8, k * 8, -r * 8, -r * 8, -k * 8, -k * 8, -r * 8, -r * 8)
end

-- File names can hold anything, so nothing in them may act as a drawing command.
local function plain(s) return (s:gsub('\\', '\\\u{2060}'):gsub('{', '\\{'):gsub('[\r\n]', ' ')) end

local function text(x, y, str, size, color, align, font, clip)
  out[#out + 1] = string.format('{\\an%d\\pos(%d,%d)\\bord0\\shad0\\q2\\fn%s\\fs%d\\1c&H%s&%s}%s', align or 4, x, y, font or 'Segoe UI Semibold', size, bgr(color),
    clip and string.format('\\clip(0,0,%d,%d)', clip, st.h) or '', plain(str))
end

local function zone(id, x, y, w, h) zones[#zones + 1] = { id = id, x = x, y = y, w = w, h = h } end
local function inside(z) return st.x >= z.x and st.x < z.x + z.w and st.y >= z.y and st.y < z.y + z.h end

local function button(id, x, y, w, label, icon, color)
  local s = st.s
  local z = { x = x, y = y, w = w, h = 36 * s }
  zone(id, z.x, z.y, z.w, z.h)
  if inside(z) then box(x, y, w, 36 * s, C.raised, 0x20) end
  text(x + w / 2, y + 18 * s, label, (icon and 18 or 16) * s, color or C.ink, 5, icon and 'Segoe MDL2 Assets' or nil)
end

local function clock(t)
  t = math.max(0, math.floor(t or 0))
  local h, m, s = math.floor(t / 3600), math.floor(t / 60) % 60, t % 60
  return h > 0 and string.format('%d:%02d:%02d', h, m, s) or string.format('%d:%02d', m, s)
end

---------------------------------------------------------------- seek preview
local function drop_thumb()
  if thumbs.shown then mp.command_native({ 'overlay-remove', 7 }); thumbs.shown = nil end
end

local function draw_thumb(t, dur, bar_y)
  local vw, vh, path = num('video-params/dw'), num('video-params/dh'), mp.get_property('path')
  if not (vw and vh and path) or vw <= 0 or vh <= 0 then return drop_thumb() end
  local f = math.min(220 * st.s / vw, 160 * st.s / vh)
  local w, h = math.max(2, math.floor(vw * f)), math.max(2, math.floor(vh * f))
  -- thumbs.rs keeps the pictures of one file at one size, so older addresses mustn't be used again.
  if thumbs.path ~= path or thumbs.w ~= w or thumbs.h ~= h then thumbs.path, thumbs.w, thumbs.h, thumbs.map, thumbs.asked = path, w, h, {}, nil end
  local step = math.max(dur / 200, 0.5)
  local key = math.floor(t / step)
  local id = key .. ':' .. w .. 'x' .. h
  if not thumbs.map[id] and thumbs.asked ~= id then
    thumbs.asked = id
    host('hz-thumb', path, tostring(key), string.format('%.4f', step), tostring(w), tostring(h))
  end
  local th = thumbs.map[id]
  for d = 1, 3 do th = th or thumbs.map[(key - d) .. ':' .. w .. 'x' .. h] or thumbs.map[(key + d) .. ':' .. w .. 'x' .. h] end
  if not th then return drop_thumb() end
  local x = math.floor(math.max(8, math.min(st.w - w - 8, st.x - w / 2)))
  local y = math.floor(bar_y - h - 34 * st.s)
  local sig = th .. '@' .. x .. ',' .. y
  if thumbs.shown ~= sig then
    mp.command_native({ 'overlay-add', 7, x, y, '&' .. th, 0, 'bgra', w, h, w * 4 })
    thumbs.shown = sig
  end
end

mp.register_script_message('hz-thumb-ready', function(path, key, addr, w, h)
  if path ~= thumbs.path then return end
  thumbs.map[key .. ':' .. w .. 'x' .. h] = addr
  render()
end)

---------------------------------------------------------------- the open tabs
-- Only with more than one. Returns how far down the rest starts.
local function draw_tabs()
  local n, s = #info.tabs, st.s
  if n < 2 then return 0 end
  local high, pad = 36 * s, 8 * s
  box(0, 0, st.w, high, C.back, 0x18)
  zone('bar', 0, 0, st.w, high)
  local room = st.w - 2 * pad
  -- Too many to read: the ones around the one in front.
  local fit = math.max(1, math.min(n, math.floor(room / (110 * s))))
  local wide = math.min(230 * s, room / fit)
  local first = math.max(1, math.min(n - fit + 1, info.tab - math.floor(fit / 2)))
  for i = first, first + fit - 1 do
    local t, x = info.tabs[i], pad + (i - first) * wide
    local z = { x = x, y = 0, w = wide, h = high }
    local over, on = inside(z), i == info.tab
    zone('tab:' .. t.id, z.x, z.y, z.w, z.h)
    if on or over then box(x, 4 * s, wide - 4 * s, high - 4 * s, C.raised, on and 0 or 0x50) end
    if on then box(x, high - 2 * s, wide - 4 * s, 2 * s, C.accent) end
    text(x + 12 * s, high / 2 + 1 * s, t.name, 15 * s, on and C.ink or C.muted, 4, nil, x + wide - 34 * s)
    if on or over then
      local c = { x = x + wide - 32 * s, y = 6 * s, w = 24 * s, h = 24 * s }
      zone('tabx:' .. t.id, c.x, c.y, c.w, c.h)
      if inside(c) then box(c.x, c.y, c.w, c.h, C.line) end
      text(c.x + c.w / 2, c.y + c.h / 2, ICON.cross, 11 * s, C.ink, 5, 'Segoe MDL2 Assets')
    end
  end
  return high
end

---------------------------------------------------------------- the controls
local function seek_time()
  local pad, dur = 20 * st.s, num('duration', 0)
  return math.max(0, math.min(1, (st.x - pad) / (st.w - 2 * pad))) * dur
end

local function draw_controls()
  local s, w, h = st.s, st.w, st.h
  local pos, dur, paused = num('time-pos', 0), num('duration', 0), mp.get_property_bool('pause')

  local down = draw_tabs()
  box(0, down, w, 52 * s, C.back, 0x38)
  zone('bar', 0, down, w, 52 * s)
  button('close', 8 * s, down + 8 * s, 40 * s, ICON.back, true)
  text(60 * s, down + 26 * s, info.title, 17 * s, C.ink, 4, nil, w - 110 * s)
  if info.total > 1 then text(w - 20 * s, down + 26 * s, info.index .. ' / ' .. info.total, 15 * s, C.muted, 6) end

  local top = h - 84 * s
  box(0, top, w, 84 * s, C.back, 0x38)
  zone('bar', 0, top, w, 84 * s)

  local pad, sy = 20 * s, top + 18 * s
  local sw = w - 2 * pad
  local over = st.drag == 'seek' or (st.y >= top and st.y < top + 34 * s and st.x >= 0)
  local th = (over and 7 or 4) * s
  local at = dur > 0 and (st.drag == 'seek' and seek_time() or pos) / dur or 0
  box(pad, sy - th / 2, sw, th, C.line)
  box(pad, sy - th / 2, sw * at, th, C.accent)
  for _, m in ipairs(info.marks) do
    if dur > 0 and m.t <= dur then box(pad + sw * m.t / dur - 1 * s, sy - 7 * s, 3 * s, 14 * s, C.ink) end
  end
  if over then dot(pad + sw * at, sy, 8 * s, C.ink) end
  zone('seek', 0, top, w, 34 * s)
  if over and dur > 0 then
    local t = seek_time()
    local label = clock(t)
    for _, m in ipairs(info.marks) do if math.abs(m.t - t) / dur * sw < 8 * s then label = label .. '  ' .. m.name end end
    draw_thumb(t, dur, top)
    text(math.max(40 * s, math.min(w - 40 * s, st.x)), top - 14 * s, label, 16 * s, C.ink, 5)
  else
    drop_thumb()
  end

  local y, x = top + 38 * s, 12 * s
  local function put(id, width, ...) button(id, x, y, width * s, ...); x = x + width * s end
  if info.total > 1 then put('prev', 40, ICON.prev, true, info.index > 1 and C.ink or C.line) end
  put('play', 44, paused and ICON.play or ICON.pause, true)
  if info.total > 1 then put('next', 40, ICON.next, true, info.index < info.total and C.ink or C.line) end
  put('mute', 40, mp.get_property_bool('mute') and ICON.mute or ICON.vol, true)
  local vy, vw, vol = y + 18 * s, 90 * s, num('volume', 100)
  box(x + 4 * s, vy - 2 * s, vw, 4 * s, C.line)
  box(x + 4 * s, vy - 2 * s, vw * math.min(1, vol / 100), 4 * s, C.ink)
  zone('volume', x, y, vw + 8 * s, 36 * s)
  st.vol = { x = x + 4 * s, w = vw }
  x = x + vw + 24 * s
  text(x, vy, clock(pos) .. ' / ' .. clock(dur), 15 * s, C.muted, 4)

  x = w - 12 * s
  local function right(id, width, ...) x = x - width * s; button(id, x, y, width * s, ...) end
  right('full', 40, st.full and ICON.window or ICON.full, true)
  if info.doga then right('doga', 40, ICON.open, true) end
  local audio, subs = 0, 0
  for _, t in ipairs(mp.get_property_native('track-list') or {}) do
    if t.type == 'audio' then audio = audio + 1 elseif t.type == 'sub' then subs = subs + 1 end
  end
  if subs > 0 then right('subs', 40, ICON.subs, true) end
  if audio > 1 then right('audio', 40, ICON.audio, true) end
  if info.total > 1 or #info.tabs > 1 then right('autoplay', 84, 'Autoplay', false, info.autoplay and C.accent or C.muted) end
  right('speed', 56, string.format('%g×', num('speed', 1)))
  right('o', 64, 'O  ' .. info.o, false, C.accent)
  x = x - 12 * s
  text(x, vy, info.plays == 1 and '1 play' or info.plays .. ' plays', 15 * s, C.muted, 6)
end

render = function()
  zones, out = {}, {}
  if st.w == 0 then return end
  -- While a video is cut, the page has the controls.
  if st.cutting then
    drop_thumb()
    return overlay:remove()
  end
  if st.shown and mp.get_property('path') then draw_controls() else drop_thumb() end
  if st.toast then
    local w = (#st.toast * 8.5 + 32) * st.s
    local y = (#info.tabs > 1 and 106 or 70) * st.s
    box(st.w / 2 - w / 2, y, w, 36 * st.s, C.back, 0x30)
    text(st.w / 2, y + 18 * st.s, st.toast, 16 * st.s, C.ink, 5)
  end
  overlay.res_x, overlay.res_y = st.w, st.h
  overlay.data = table.concat(out, '\n')
  overlay:update()
end

local function toast(msg)
  st.toast = msg
  if toast_timer then toast_timer:kill() end
  toast_timer = mp.add_timeout(2, function() st.toast = nil; render() end)
  render()
end

local function wake()
  st.shown = true
  if hide_timer then hide_timer:kill() end
  hide_timer = mp.add_timeout(1.6, function()
    local held = st.drag
    for _, z in ipairs(zones) do held = held or (z.id == 'bar' and inside(z)) end
    if held or mp.get_property_bool('pause') then return wake() end
    st.shown = false
    render()
  end)
  render()
end

---------------------------------------------------------------- input
local function cycle(prop, name)
  mp.commandv('cycle', prop)
  local id = mp.get_property(prop)
  local label = id == 'no' and 'off' or (mp.get_property('current-tracks/' .. name .. '/title') or mp.get_property('current-tracks/' .. name .. '/lang') or id)
  toast((name == 'sub' and 'Subtitles: ' or 'Audio: ') .. tostring(label))
end

local function play_pause()
  if mp.get_property_bool('eof-reached') then mp.commandv('seek', 0, 'absolute') end
  mp.commandv('cycle', 'pause')
  if mp.get_property_bool('eof-reached') then mp.set_property_bool('pause', false) end
  wake()
end

local function seek(by) mp.commandv('seek', by, 'relative+exact'); wake() end
local function volume(by) mp.commandv('add', 'volume', by); toast('Volume ' .. math.floor(num('volume', 100) + 0.5) .. '%') end
local function speed(by)
  mp.set_property_number('speed', math.max(0.25, math.min(4, num('speed', 1) + by)))
  toast(string.format('Speed %g×', num('speed', 1)))
end
local function drag_volume() mp.set_property_number('volume', math.max(0, math.min(1, (st.x - st.vol.x) / st.vol.w)) * 100) end

local act = {
  close = function() host('hz-close') end,
  next = function() host('hz-next') end,
  prev = function() host('hz-prev') end,
  o = function() host('hz-o'); toast('Counted') end,
  full = function() host('hz-fullscreen') end,
  doga = function() host('hz-doga') end,
  play = play_pause,
  autoplay = function()
    host('hz-autoplay')
    toast(info.autoplay and 'Autoplay off' or #info.tabs > 1 and 'Autoplay on: the next tab plays when this one ends' or 'Autoplay on: the next video plays when this one ends')
  end,
  mute = function() mp.commandv('cycle', 'mute'); render() end,
  subs = function() cycle('sid', 'sub') end,
  audio = function() cycle('aid', 'audio') end,
  speed = function()
    local now = num('speed', 1)
    mp.set_property_number('speed', now < 1 and 1 or now < 1.5 and 1.5 or now < 2 and 2 or now < 2.5 and 0.5 or 1)
    render()
  end,
}

local function hit()
  for i = #zones, 1, -1 do if inside(zones[i]) then return zones[i].id end end
end

local click_timer
mp.add_forced_key_binding('MBTN_LEFT', 'hz-left', function(e)
  if e.event == 'down' then
    local id = st.shown and hit() or nil
    if id == 'seek' then st.drag = 'seek'
    elseif id == 'volume' then st.drag = 'volume'; drag_volume()
    elseif act[id] then act[id]()
    elseif id and id:match('^tabx?:') then host(id:match('^tabx') and 'hz-tab-close' or 'hz-tab', id:match('%d+'))
    elseif not id then
      -- wait a moment, so a double-click doesn't also pause
      if click_timer then click_timer:kill() end
      click_timer = mp.add_timeout(0.22, function() click_timer = nil; play_pause() end)
    end
  elseif e.event == 'up' then
    if st.drag == 'seek' then mp.commandv('seek', seek_time(), 'absolute+exact') end
    st.drag = nil
  end
  wake()
end, { complex = true })

local function bind(keys, fn, opts)
  for i, k in ipairs(type(keys) == 'table' and keys or { keys }) do mp.add_forced_key_binding(k, 'hz-' .. k .. i, fn, opts) end
end
local again = { repeatable = true }
bind('MBTN_LEFT_DBL', function()
  if st.shown and hit() then return end
  if click_timer then click_timer:kill(); click_timer = nil end
  act.full()
end)
bind('MBTN_MID', function()
  local id = st.shown and hit()
  if id and id:match('^tabx?:') then host('hz-tab-close', id:match('%d+')) end
end)
bind('Ctrl+TAB', function() host('hz-tab-next') end)
bind('Ctrl+Shift+TAB', function() host('hz-tab-prev') end)
bind('Ctrl+w', function() host('hz-tab-close') end)
bind('a', act.autoplay)
bind({ 'MBTN_BACK', 'BS' }, act.close)
bind('ESC', function() if st.full then act.full() else act.close() end end)
bind({ 'SPACE', 'k', 'PLAYPAUSE' }, play_pause)
bind({ 'f', 'ENTER', 'F11' }, act.full)
bind('LEFT', function() seek(-5) end, again)
bind('RIGHT', function() seek(5) end, again)
bind('Ctrl+LEFT', function() seek(-60) end, again)
bind('Ctrl+RIGHT', function() seek(60) end, again)
bind({ ',', 'Shift+LEFT' }, function() mp.commandv('frame-back-step') end, again)
bind({ '.', 'Shift+RIGHT' }, function() mp.commandv('frame-step') end, again)
bind({ 'UP', 'WHEEL_UP' }, function() volume(5) end, again)
bind({ 'DOWN', 'WHEEL_DOWN' }, function() volume(-5) end, again)
bind('m', act.mute)
bind({ 'PGDWN', 'n', 'NEXT' }, act.next)
bind({ 'PGUP', 'p', 'PREV' }, act.prev)
bind('HOME', function() mp.commandv('seek', 0, 'absolute'); wake() end)
bind('v', act.subs)
bind('b', act.audio)
bind('[', function() speed(-0.25) end, again)
bind(']', function() speed(0.25) end, again)
bind('o', act.o)
bind('O', function() host('hz-o-undo'); toast('Took one off') end)
bind('F9', function() host('hz-hide') end)
for i = 0, 9 do bind(tostring(i), function() mp.commandv('seek', i * 10, 'absolute-percent'); wake() end) end

mp.observe_property('mouse-pos', 'native', function(_, m)
  if not m then return end
  if not m.hover and not st.drag then
    st.x, st.y = -1, -1
    return render()
  end
  if m.x == st.x and m.y == st.y then return end
  st.x, st.y = m.x, m.y
  if st.drag == 'volume' then drag_volume() end
  if st.drag == 'seek' then mp.commandv('seek', seek_time(), 'absolute+keyframes') end
  wake()
end)

mp.observe_property('osd-dimensions', 'native', function(_, d)
  if not d then return end
  st.w, st.h = d.w, d.h
  st.s = math.max(1, num('display-hidpi-scale', 1))
  render()
end)
-- It can become known after the size.
mp.observe_property('display-hidpi-scale', 'number', function(_, v)
  st.s = math.max(1, v or 1)
  render()
end)
for _, p in ipairs({ 'pause', 'duration', 'speed', 'mute', 'volume', 'track-list' }) do
  mp.observe_property(p, 'native', function() if st.shown then render() end end)
end
mp.observe_property('eof-reached', 'bool', function(_, v)
  -- Not while the bar is held at the very end.
  if v and not st.drag then host('hz-ended', mp.get_property('path') or '') end
end)
mp.add_periodic_timer(0.25, function() if st.shown and mp.get_property('path') then render() end end)

mp.register_script_message('hz-info', function(json)
  local v = utils.parse_json(json)
  if not v then return end
  local fresh = v.title ~= info.title or v.index ~= info.index or v.tab ~= info.tab or #v.tabs ~= #info.tabs
  info = v
  if v.resumed then toast('Picked up where you left off. Home starts over.') end
  if fresh then wake() else render() end
end)

mp.register_script_message('hz-cutting', function(v)
  st.cutting = v == 'yes'
  st.toast = nil
  render()
end)

mp.register_script_message('hz-full', function(v)
  st.full = v == 'yes'
  render()
end)
