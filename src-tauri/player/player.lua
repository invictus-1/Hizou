-- Hizou's player controls: a small Dōga, drawn inside mpv so they never lag behind the video.
-- The host (src/player.rs) keeps the queue and the counts; this draws and passes on clicks.

local utils = require 'mp.utils'
local overlay = mp.create_osd_overlay('ass-events')

local C = { ink = 'e9efee', muted = 'a3b3b5', line = '45585d', accent = '3fd6b0', back = '0a1012', raised = '1a2629' }
local ICON = { back = '\u{E72B}', play = '\u{E768}', pause = '\u{E769}', next = '\u{E893}', prev = '\u{E892}', vol = '\u{E767}', mute = '\u{E74F}',
  full = '\u{E740}', window = '\u{E73F}', subs = '\u{ED1E}', audio = '\u{E8D6}', open = '\u{E8A7}', cross = '\u{E711}', library = '\u{E8A9}', strip = '\u{E786}', again = '\u{E8ED}' }

local info = { title = '', plays = 0, o = 0, index = 1, total = 1, marks = {}, tabs = {}, tab = 1, closed = 0 }
local st = { w = 0, h = 0, s = 1, x = -1, y = -1, shown = false, drag = nil, toast = nil }
local zones, out = {}, {}
local thumbs = { map = {}, shown = nil, asked = nil, path = nil }
-- The strip of little pictures under the video. `x` is how far it's scrolled, `hand` until when it stays where it was put.
local strip = { x = 0, hand = 0, shown = nil }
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
  out[#out + 1] = string.format('{\\an%d\\pos(%d,%d)\\bord0\\shad0\\q2\\fn%s\\fs%d\\1c&H%s&%s}%s', align or 4, x, y, font or info.font or 'Segoe UI Semibold', size, bgr(color),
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

-- A text in the language Hizou speaks: the host sends them all along with what's playing (PLAYER in src/player.rs).
local function tr(s, what)
  local t = ((info.words or {})[s] or s):gsub('||.*', ''):gsub('{what}', function() return tostring(what) end)
  return t
end
-- How many letters' room a text takes. Chinese, Japanese and Korean ones are twice as wide.
local function wide(s)
  local n = 0
  for c in s:gmatch('[%z\1-\127\194-\244][\128-\191]*') do n = n + (#c >= 3 and c ~= '…' and c ~= '’' and 1.9 or 1) end
  return n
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
  if thumbs.path ~= path or thumbs.w ~= w or thumbs.h ~= h then
    thumbs.path, thumbs.w, thumbs.h, thumbs.map, thumbs.asked, thumbs.ask = path, w, h, {}, nil, (thumbs.ask or 0) + 1
  end
  local step = math.max(dur / 200, 0.5)
  local key = math.floor(t / step)
  local id = key .. ':' .. w .. 'x' .. h
  if not thumbs.map[id] and thumbs.asked ~= id then
    thumbs.asked = id
    host('hz-thumb', path, tostring(key), string.format('%.4f', step), tostring(w), tostring(h), tostring(thumbs.ask))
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

-- `ask` says which question this answers. The same video can be back after two others, and an answer from before that
-- still be on its way: the picture it speaks of is gone by then, and reading it would end Hizou.
mp.register_script_message('hz-thumb-ready', function(path, key, addr, w, h, ask)
  if path ~= thumbs.path or tonumber(ask) ~= thumbs.ask then return end
  thumbs.map[key .. ':' .. w .. 'x' .. h] = addr
  render()
end)

---------------------------------------------------------------- the strip
local function drop_strip()
  strip.jump = true
  if strip.shown then mp.command_native({ 'overlay-remove', 8 }); strip.shown = nil end
end

-- How high its pictures are, or nothing if it's off or the window has no room for it.
local function strip_high()
  local s = st.s
  if info.strip == false or st.h < 420 * s or st.w < 320 * s then return nil end
  return math.floor(math.min(84, st.h / s * 0.14) * s)
end

-- How it's laid out, or nothing if there's no room or no length yet.
local function strip_plan()
  local vw, vh, dur, s, h = num('video-params/dw', 0), num('video-params/dh', 0), num('duration', 0), st.s, strip_high()
  if not h or vw <= 0 or vh <= 0 or dur < 2 then return nil end
  local w = math.max(2, math.min(math.floor(h * vw / vh), math.floor(h * 2.4)))
  local gap = math.floor(6 * s)
  -- A moment every six seconds, but never too few to look through, or more than anyone would.
  local n = math.max(10, math.min(120, math.ceil(dur / 6)))
  return { w = w, h = h, gap = gap, n = n, dur = dur, all = n * (w + gap) - gap, tall = h + math.floor(26 * s) }
end

-- Where the strip wants to be: the moment that plays in the middle, unless it was just scrolled by hand.
local function strip_goal(p)
  local most = p.all - st.w
  if most <= 0 then return most / 2 end
  if st.drag == 'strip' or mp.get_time() < strip.hand then return math.max(0, math.min(most, strip.goal or strip.x)) end
  local t = st.drag == 'seek' and st.seek_at or num('time-pos', 0)
  strip.goal = nil
  return math.max(0, math.min(most, t / p.dur * p.all - st.w / 2))
end

local glide
local function draw_strip(p, y)
  local s, path = st.s, mp.get_property('path')
  -- The video can go while this is being drawn.
  if not path then return drop_strip() end
  local sig = table.concat({ path, p.n, p.w, p.h, p.gap }, '|')
  if strip.sig ~= sig then
    strip.sig, strip.path, strip.addr, strip.look = sig, path, nil, nil
    strip.n, strip.w, strip.h = p.n, p.w, p.h
    strip.jump, strip.ask = true, (strip.ask or 0) + 1
    host('hz-strip', path, tostring(p.n), tostring(p.gap), tostring(p.w), tostring(p.h), string.format('%.3f', p.dur), tostring(strip.ask))
  end
  local goal = strip_goal(p)
  if strip.jump or st.drag == 'strip' then strip.x, strip.jump = goal, false end
  if math.abs(goal - strip.x) > 0.5 then glide:resume() else strip.x = goal; glide:kill() end
  local x0, step = math.floor(strip.x + 0.5), p.w + p.gap
  local now, over = math.floor(num('time-pos', 0) / p.dur * p.n), nil
  zone('strip', 0, y - 6 * s, st.w, p.tall)
  local first, last = math.max(0, math.floor(x0 / step)), math.min(p.n - 1, math.floor((x0 + st.w) / step))
  local look = math.floor((first + last) / 2)
  if strip.look ~= look then strip.look = look; host('hz-strip-look', tostring(look)) end
  -- The pictures are see-through between them, and lie over what's drawn: what's around one shows.
  for i = first, last do
    local x = i * step - x0
    local here = { x = x - p.gap / 2, y = y, w = step, h = p.h }
    if inside(here) and st.drag ~= 'strip' then over = i end
    local ring = i == now and C.accent or over == i and C.ink or nil
    local b = math.floor(3 * s)
    if ring then box(x - b, y - b, p.w + 2 * b, p.h + 2 * b, ring) elseif not strip.addr then box(x, y, p.w, p.h, C.raised) end
    local mark
    for _, m in ipairs(info.marks) do if math.floor(m.t / p.dur * p.n) == i then mark = true end end
    if p.w >= 52 * s or i % 2 == 0 then
      text(x + p.w / 2, y + p.h + 12 * s, clock((i + 0.5) * p.dur / p.n), 12 * s, (i == now or mark) and C.accent or over == i and C.ink or C.muted, 5)
    end
  end
  strip.over = over
  if not strip.addr then return drop_strip() end
  local left, from = math.max(0, -x0), math.max(0, x0)
  local wide = math.min(st.w - left, p.all - from)
  if wide < 1 then return drop_strip() end
  local shown = strip.addr .. '@' .. left .. ',' .. from .. ',' .. y .. ',' .. wide .. '#' .. (strip.version or 0)
  if strip.shown ~= shown then
    mp.command_native({ 'overlay-add', 8, left, math.floor(y), '&' .. strip.addr, from * 4, 'bgra', wide, p.h, p.all * 4 })
    strip.shown = shown
  end
end

mp.register_script_message('hz-strip-ready', function(path, n, w, h, addr, ask)
  if tonumber(ask) ~= strip.ask or path ~= strip.path or tonumber(n) ~= strip.n or tonumber(w) ~= strip.w or tonumber(h) ~= strip.h then return end
  strip.addr, strip.version = addr, (strip.version or 0) + 1
  if st.shown then render() end
end)

-- Hizou empties its memory of these pictures: nothing here may use one of their addresses again.
mp.register_script_message('hz-pictures-gone', function()
  drop_thumb()
  drop_strip()
  thumbs.path, thumbs.map, thumbs.asked = nil, {}, nil
  strip.sig, strip.path, strip.addr = nil, nil, nil
  if st.shown then render() end
end)

-- Scrolls by so much, and stays there for a moment before it follows the video again.
local function scroll_strip(by)
  local p = strip_plan()
  if not p or p.all <= st.w then return end
  strip.goal = math.max(0, math.min(p.all - st.w, (strip.goal or strip.x) + by))
  strip.hand = mp.get_time() + 4
end

glide = mp.add_periodic_timer(1 / 60, function()
  local p = st.shown and strip_plan()
  if not p then return glide:kill() end
  local goal = strip_goal(p)
  strip.x = strip.x + (goal - strip.x) * 0.22
  render()
end)
glide:kill()

---------------------------------------------------------------- the open tabs
-- The library is the first one, always there: the way back for adding more. Returns how far down the rest starts.
local function tab_plan()
  local n, s = #info.tabs, st.s
  local lib = math.max(104, 45 + wide(tr('Library')) * 8.3) * s
  local x0 = 16 * s + lib
  local room = math.max(60 * s, st.w - x0 - 8 * s)
  local fit = math.max(1, math.min(n, math.floor(room / (110 * s))))
  return { n = n, lib = lib, x = x0, fit = fit, wide = math.min(230 * s, room / fit) }
end

local function draw_tabs()
  local s = st.s
  local p = tab_plan()
  if p.n < 1 then return 0 end
  local high, wide = 36 * s, p.wide
  box(0, 0, st.w, high, C.back, 0x18)
  zone('bar', 0, 0, st.w, high)
  zone('tabs', 0, 0, st.w, high)
  local lib = { x = 8 * s, y = 0, w = p.lib, h = high }
  zone('close', lib.x, lib.y, lib.w, lib.h)
  if inside(lib) then box(lib.x, 4 * s, lib.w, high - 4 * s, C.raised, 0x50) end
  text(lib.x + 10 * s, high / 2 + 1 * s, ICON.library, 14 * s, C.accent, 4, 'Segoe MDL2 Assets')
  text(lib.x + 34 * s, high / 2 + 1 * s, tr('Library'), 15 * s, C.ink, 4, nil, lib.x + lib.w)
  box(lib.x + lib.w + 3 * s, 10 * s, 1 * s, high - 20 * s, C.line)
  -- Too many to read: the ones around the one in front, or where the wheel went.
  local which = info.tab .. ':' .. p.n
  if st.tabs_for ~= which then
    st.tabs_for = which
    if st.drag ~= 'tab' then st.tabs_at = nil end -- (what's held stays under the mouse)
  end
  local first = math.max(1, math.min(p.n - p.fit + 1, st.tabs_at or info.tab - math.floor(p.fit / 2)))
  st.tabs_first = first
  -- While one is dragged, the others make room where it would land.
  local d = st.drag == 'tab' and st.held and st.held.moved and st.held or nil
  local order = {}
  for i, t in ipairs(info.tabs) do if not (d and t.id == d.id) then order[#order + 1] = { t = t, i = i } end end
  if d then
    local at = math.floor((st.x - d.grab - p.x) / wide + 0.5) + first
    d.to = math.max(1, math.min(p.n, at))
    table.insert(order, d.to, { gap = true })
  end
  local function tab(t, x, on, over, up)
    if on or over or up then box(x, 4 * s, wide - 4 * s, high - 4 * s, up and C.line or C.raised, (on or up) and 0 or 0x50) end
    if on then box(x, high - 2 * s, wide - 4 * s, 2 * s, C.accent) end
    text(x + 12 * s, high / 2 + 1 * s, t.name, 15 * s, (on or up) and C.ink or C.muted, 4, nil, x + wide - 34 * s)
  end
  for k = first, math.min(p.n, first + p.fit - 1) do
    local o, x = order[k], p.x + (k - first) * wide
    if o and not o.gap then
      local z = { x = x, y = 0, w = wide, h = high }
      local over, on = not d and inside(z), o.i == info.tab
      zone('tab:' .. o.t.id, z.x, z.y, z.w, z.h)
      tab(o.t, x, on, over)
      if (on or over) and not d then
        local c = { x = x + wide - 32 * s, y = 6 * s, w = 24 * s, h = 24 * s }
        zone('tabx:' .. o.t.id, c.x, c.y, c.w, c.h)
        if inside(c) then box(c.x, c.y, c.w, c.h, C.line) end
        text(c.x + c.w / 2, c.y + c.h / 2, ICON.cross, 11 * s, C.ink, 5, 'Segoe MDL2 Assets')
      end
    end
  end
  if d then
    for i, t in ipairs(info.tabs) do
      if t.id == d.id then tab(t, math.max(p.x, math.min(st.w - wide, st.x - d.grab)), i == info.tab, false, true) end
    end
  end
  return high
end

-- What a right-click on a tab offers.
local function open_menu(id)
  local at
  for i, t in ipairs(info.tabs) do if t.id == id then at = i end end
  if not at then return end
  local items = { { tr('Close'), tr('Ctrl||key') .. '+W', function() host('hz-tab-close', tostring(id)) end } }
  if #info.tabs > 1 then items[#items + 1] = { tr('Close the others'), '', function() host('hz-tab-others', tostring(id)) end } end
  if at < #info.tabs then items[#items + 1] = { tr('Close those to the right'), '', function() host('hz-tab-after', tostring(id)) end } end
  if at > 1 then items[#items + 1] = { tr('Move to the start'), '', function() host('hz-tab-move', tostring(id), '0') end } end
  if (info.closed or 0) > 0 then items[#items + 1] = { tr('Open the last closed again'), tr('Ctrl||key') .. '+' .. tr('Shift||key') .. '+T', function() host('hz-tab-reopen') end } end
  st.menu = { x = st.x, y = st.y, items = items }
end

local function draw_menu()
  local m, s = st.menu, st.s
  local w, row, pad = 290, 34 * s, 6 * s
  for _, it in ipairs(m.items) do w = math.max(w, wide(it[1]) * 8 + wide(it[2]) * 7 + 56) end
  w = w * s
  local h = #m.items * row + 2 * pad
  local x, y = math.max(4 * s, math.min(st.w - w - 4 * s, m.x)), math.max(4 * s, math.min(st.h - h - 4 * s, m.y))
  box(x - 1 * s, y - 1 * s, w + 2 * s, h + 2 * s, C.line)
  box(x, y, w, h, C.back)
  zone('menu', x, y, w, h)
  for i, it in ipairs(m.items) do
    local z = { x = x, y = y + pad + (i - 1) * row, w = w, h = row }
    zone('menu:' .. i, z.x, z.y, z.w, z.h)
    if inside(z) then box(z.x + 4 * s, z.y, z.w - 8 * s, z.h, C.raised) end
    text(x + 16 * s, z.y + row / 2, it[1], 15 * s, C.ink, 4)
    if it[2] ~= '' then text(x + w - 16 * s, z.y + row / 2, it[2], 13 * s, C.muted, 6) end
  end
end

---------------------------------------------------------------- the controls
-- In a window the video sits above the bottom bar, whose room stays free when the bar goes: nothing jumps. Before the
-- length is known the strip is counted in. In fullscreen the bar lies over the picture, and the page cuts without one.
local function make_room()
  local dur, room = num('duration'), 0
  if not st.full and not st.cutting and st.h > 0 then
    local high = not (dur and dur < 2) and strip_high()
    room = math.min(0.6, (84 * st.s + (high and high + math.floor(26 * st.s) or 0)) / st.h)
  end
  if st.room == room then return end
  st.room = room
  mp.set_property_number('video-margin-ratio-bottom', room)
end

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

  local plan = strip_plan()
  local low = plan and plan.tall or 0
  local top = h - 84 * s - low
  box(0, top, w, 84 * s + low, C.back, 0x38)
  zone('bar', 0, top, w, 84 * s + low)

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

  local audio, subs = 0, 0
  for _, t in ipairs(mp.get_property_native('track-list') or {}) do
    if t.type == 'audio' then audio = audio + 1 elseif t.type == 'sub' then subs = subs + 1 end
  end
  local several = info.total > 1 or #info.tabs > 1
  local played, time = info.played or '', clock(pos) .. ' / ' .. clock(dur)
  -- In a narrow window something has to go: first the plays, then the volume's line (Shift with the wheel and the arrows
  -- still change it), then the length.
  local auto = math.max(84, math.ceil(wide(tr('Autoplay')) * 8 + 16))
  local room = w / s - (24 + 84 + (info.total > 1 and 80 or 0)) - (40 * 3 + 56 + 64 + 12)
    - (info.doga and 40 or 0) - (subs > 0 and 40 or 0) - (audio > 1 and 40 or 0) - (several and auto or 0)
  local need = #time * 8
  local plays = room >= need + 114 + wide(played) * 8 + 12
  local line = room >= need + 114
  if not line and room < need + 16 then time = clock(pos) end

  local y, x = top + 38 * s, 12 * s
  local function put(id, width, ...) button(id, x, y, width * s, ...); x = x + width * s end
  if info.total > 1 then put('prev', 40, ICON.prev, true, info.index > 1 and C.ink or C.line) end
  put('play', 44, paused and ICON.play or ICON.pause, true)
  if info.total > 1 then put('next', 40, ICON.next, true, info.index < info.total and C.ink or C.line) end
  put('mute', 40, mp.get_property_bool('mute') and ICON.mute or ICON.vol, true)
  local vy, vw, vol = y + 18 * s, 90 * s, num('volume', 100)
  if line then
    box(x + 4 * s, vy - 2 * s, vw, 4 * s, C.line)
    box(x + 4 * s, vy - 2 * s, vw * math.min(1, vol / 100), 4 * s, C.ink)
    zone('volume', x, y, vw + 8 * s, 36 * s)
    st.vol = { x = x + 4 * s, w = vw }
    x = x + vw + 24 * s
  else
    x = x + 8 * s
  end
  text(x, vy, time, 15 * s, C.muted, 4)

  x = w - 12 * s
  local function right(id, width, ...) x = x - width * s; button(id, x, y, width * s, ...) end
  right('full', 40, st.full and ICON.window or ICON.full, true)
  right('strip', 40, ICON.strip, true, info.strip ~= false and C.accent or C.ink)
  if info.doga then right('doga', 40, ICON.open, true) end
  right('again', 40, ICON.again, true, info['repeat'] and C.accent or C.ink)
  if subs > 0 then right('subs', 40, ICON.subs, true) end
  if audio > 1 then right('audio', 40, ICON.audio, true) end
  if several then right('autoplay', auto, tr('Autoplay'), false, info.autoplay and C.accent or C.muted) end
  right('speed', 56, string.format('%g×', num('speed', 1)))
  right('o', 64, 'O  ' .. info.o, false, C.accent)
  if plays then text(x - 12 * s, vy, played, 15 * s, C.muted, 6) end
  if plan then draw_strip(plan, math.floor(h - low + 2 * s)) else drop_strip() end
  if st.menu then draw_menu() end
end

render = function()
  zones, out = {}, {}
  if st.w == 0 then return end
  st.drawn = num('time-pos')
  make_room()
  -- While a video is cut, the page has the controls.
  if st.cutting then
    drop_thumb(); drop_strip()
    return overlay:remove()
  end
  -- A mistake in here may cost a picture of the controls, never the player's keys: mpv ends the whole script for one.
  local fine, why = true, nil
  if st.shown and mp.get_property('path') then fine, why = pcall(draw_controls) else drop_thumb(); drop_strip() end
  if not fine then mp.msg.error('drawing: ' .. tostring(why)) end
  if st.toast then
    local w = (wide(st.toast) * 8.5 + 32) * st.s
    local y = (#info.tabs > 0 and 106 or 70) * st.s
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
    local held = st.drag or st.menu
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
  local label = id == 'no' and tr('off||subtitles or sound') or (mp.get_property('current-tracks/' .. name .. '/title') or mp.get_property('current-tracks/' .. name .. '/lang') or id)
  toast(name == 'sub' and tr('Subtitles: {what}', label) or tr('Audio: {what}', label))
end

local function play_pause()
  if mp.get_property_bool('eof-reached') then mp.commandv('seek', 0, 'absolute') end
  mp.commandv('cycle', 'pause')
  if mp.get_property_bool('eof-reached') then mp.set_property_bool('pause', false) end
  wake()
end

local function seek(by) mp.commandv('seek', by, 'relative+exact'); wake() end
local function volume(by) mp.commandv('add', 'volume', by); toast(tr('Volume {what}%', math.floor(num('volume', 100) + 0.5))) end
local function speed(by)
  mp.set_property_number('speed', math.max(0.25, math.min(4, num('speed', 1) + by)))
  toast(tr('Speed {what}×', string.format('%g', num('speed', 1))))
end
local function drag_volume() mp.set_property_number('volume', math.max(0, math.min(1, (st.x - st.vol.x) / st.vol.w)) * 100) end

-- To another tab. It's in front right away: the host needs a moment, on a busy PC a longer one. What it says about the tab
-- before counts for nothing until it got here (`went`).
local wishes = 0
local function go_tab(id)
  for i, t in ipairs(info.tabs) do
    if t.id == id then
      if i ~= info.tab then info.tab, info.title, info.marks, strip.hand = i, t.name, {}, 0 end
      wishes = wishes + 1
      st.going = { id = id, n = wishes }
      host('hz-tab', tostring(id), tostring(wishes))
      return wake()
    end
  end
end
local function turn_tab(by)
  local n = #info.tabs
  if n > 1 then go_tab(info.tabs[(info.tab - 1 + by) % n + 1].id) end
end

local act = {
  close = function() host('hz-close') end,
  strip = function()
    info.strip = info.strip == false
    strip.jump = true
    host('hz-strip-on', info.strip and 'yes' or 'no')
    toast(info.strip and tr('Little pictures under the video: on') or tr('Little pictures under the video: off'))
  end,
  again = function()
    host('hz-repeat')
    toast(info['repeat'] and tr('Repeat off') or info.autoplay and tr('Repeat on: this video starts again when it ends, also with Autoplay') or tr('Repeat on: this video starts again when it ends'))
  end,
  next = function() host('hz-next') end,
  prev = function() host('hz-prev') end,
  o = function() host('hz-o'); toast(tr('Counted')) end,
  full = function() host('hz-fullscreen') end,
  doga = function() host('hz-doga') end,
  play = play_pause,
  autoplay = function()
    host('hz-autoplay')
    toast(info.autoplay and tr('Autoplay off') or #info.tabs > 1 and tr('Autoplay on: the next tab plays when this one ends') or tr('Autoplay on: the next video plays when this one ends'))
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
-- On any of these, whatever lies over it.
local function within(id)
  for _, z in ipairs(zones) do if z.id == id and inside(z) then return true end end
end

local click_timer
mp.add_forced_key_binding('MBTN_LEFT', 'hz-left', function(e)
  -- Where the mouse is now: on a busy PC the last place heard of can be an old one, and a click would count as a drag.
  local m = mp.get_property_native('mouse-pos')
  if m and (m.x ~= st.x or m.y ~= st.y) then
    st.x, st.y = m.x, m.y
    if st.held and math.abs(st.x - st.held.x) > 5 * st.s then st.held.moved = true end
    if e.event == 'down' then render() end
  end
  if e.event == 'down' then
    local id = st.shown and hit() or nil
    if st.menu then
      local it = st.menu.items[tonumber(id and id:match('^menu:(%d+)') or 0)]
      if it then st.menu = nil; it[3]() elseif id ~= 'menu' then st.menu = nil end
      return wake()
    end
    if id == 'seek' then st.drag, st.seek_at = 'seek', seek_time()
    elseif id == 'strip' then
      st.drag, st.held = 'strip', { x = st.x, from = strip.x, over = strip.over, moved = false }
      strip.goal = strip.x
    elseif id and id:match('^tab:') then
      -- Like in a browser: it comes to the front as it's pressed, and can be dragged along from there.
      local n, p = tonumber(id:match('%d+')), tab_plan()
      st.tabs_at = st.tabs_first
      for i, t in ipairs(info.tabs) do
        if t.id == n then st.drag, st.held = 'tab', { id = n, i = i, x = st.x, grab = st.x - (p.x + (i - st.tabs_first) * p.wide), moved = false } end
      end
      go_tab(n)
    elseif id == 'volume' then st.drag = 'volume'; drag_volume()
    elseif act[id] then act[id]()
    elseif id and id:match('^tabx:') then host('hz-tab-close', id:match('%d+'))
    elseif not id then
      -- wait a moment, so a double-click doesn't also pause
      if click_timer then click_timer:kill() end
      click_timer = mp.add_timeout(0.22, function() click_timer = nil; play_pause() end)
    end
  elseif e.event == 'up' then
    local p = st.drag == 'strip' and not st.held.moved and st.held.over and strip_plan()
    if st.drag == 'seek' then mp.commandv('seek', seek_time(), 'absolute+exact')
    -- The very picture that was clicked.
    elseif p then strip.hand = 0; mp.commandv('seek', (st.held.over + 0.5) * p.dur / p.n, 'absolute+keyframes')
    elseif st.drag == 'strip' then strip.hand = mp.get_time() + 4
    elseif st.drag == 'tab' and st.held.moved and st.held.to and st.held.to ~= st.held.i then
      for i, t in ipairs(info.tabs) do
        if t.id == st.held.id then
          local front = info.tabs[info.tab]
          table.insert(info.tabs, math.min(st.held.to, #info.tabs), table.remove(info.tabs, i))
          for k, o in ipairs(info.tabs) do if o == front then info.tab = k end end
          break
        end
      end
      host('hz-tab-move', tostring(st.held.id), tostring(st.held.to - 1))
    end
    st.drag, st.held = nil, nil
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
bind('MBTN_RIGHT', function()
  local id = st.shown and not st.drag and hit()
  st.menu = nil
  if id and id:match('^tabx?:') then open_menu(tonumber(id:match('%d+'))) end
  wake()
end)
-- As in a browser. (With Caps Lock on, a letter arrives as a capital.)
bind({ 'Ctrl+TAB', 'Ctrl+PGDWN', 'Alt+RIGHT' }, function() turn_tab(1) end)
bind({ 'Ctrl+Shift+TAB', 'Ctrl+PGUP', 'Alt+LEFT' }, function() turn_tab(-1) end)
bind({ 'Alt+Shift+RIGHT', 'Ctrl+Shift+PGDWN' }, function() host('hz-tab-right'); wake() end, again)
bind({ 'Alt+Shift+LEFT', 'Ctrl+Shift+PGUP' }, function() host('hz-tab-left'); wake() end, again)
bind({ 'Ctrl+w', 'Ctrl+W', 'Ctrl+F4' }, function() host('hz-tab-close') end)
bind('Ctrl+t', act.close)
bind('Ctrl+T', function() host('hz-tab-reopen') end)
for i = 1, 9 do
  bind('Ctrl+' .. i, function() local t = info.tabs[i == 9 and #info.tabs or i]; if t then go_tab(t.id) end end)
end
bind('t', act.strip)
bind('a', act.autoplay)
bind('r', act.again)
bind({ 'MBTN_BACK', 'BS' }, act.close)
bind('ESC', function()
  if st.menu then st.menu = nil; render() elseif st.full then act.full() else act.close() end
end)
bind({ 'SPACE', 'k', 'PLAYPAUSE' }, play_pause)
bind({ 'f', 'ENTER', 'F11' }, act.full)
bind('LEFT', function() seek(-5) end, again)
bind('RIGHT', function() seek(5) end, again)
bind('Ctrl+LEFT', function() seek(-60) end, again)
bind('Ctrl+RIGHT', function() seek(60) end, again)
bind({ ',', 'Shift+LEFT' }, function() mp.commandv('frame-back-step') end, again)
bind({ '.', 'Shift+RIGHT' }, function() mp.commandv('frame-step') end, again)
bind('UP', function() volume(5) end, again)
bind('DOWN', function() volume(-5) end, again)
-- The wheel goes through the video, down is on, like along the strip. Not past its end: that would open the next one.
local function through(by)
  local at, dur = num('time-pos'), num('duration', 0)
  if not at then return end
  if by > 0 and dur > 0 and at + by > dur - 0.5 then
    if at < dur - 1 then mp.commandv('seek', dur - 0.5, 'absolute+exact') end
    return wake()
  end
  seek(by)
end
-- Over the strip or the tabs it goes along them, and over the loudspeaker it's the volume.
local function wheel(by)
  if st.shown and within('strip') then
    scroll_strip(by * 150 * st.s); wake()
  elseif st.shown and within('tabs') then
    st.tabs_at = math.max(1, math.min(#info.tabs, (st.tabs_first or 1) + by)); wake()
  elseif st.shown and (within('volume') or within('mute')) then volume(-5 * by)
  else
    local dur = num('duration', 0)
    through(by * (dur > 0 and dur < 60 and 1 or 5))
  end
end
bind({ 'WHEEL_UP', 'WHEEL_LEFT' }, function() wheel(-1) end, again)
bind({ 'WHEEL_DOWN', 'WHEEL_RIGHT' }, function() wheel(1) end, again)
bind({ 'Ctrl+WHEEL_UP', 'Ctrl+WHEEL_LEFT' }, function() through(-60) end, again)
bind({ 'Ctrl+WHEEL_DOWN', 'Ctrl+WHEEL_RIGHT' }, function() through(60) end, again)
-- (With Shift, some mice and Windows itself make it a wheel to the side.)
bind({ 'Shift+WHEEL_UP', 'Shift+WHEEL_LEFT' }, function() volume(5) end, again)
bind({ 'Shift+WHEEL_DOWN', 'Shift+WHEEL_RIGHT' }, function() volume(-5) end, again)
bind('m', act.mute)
bind({ 'PGDWN', 'n', 'NEXT' }, act.next)
bind({ 'PGUP', 'p', 'PREV' }, act.prev)
bind('HOME', function() mp.commandv('seek', 0, 'absolute'); wake() end)
bind('v', act.subs)
bind('b', act.audio)
bind('[', function() speed(-0.25) end, again)
bind(']', function() speed(0.25) end, again)
bind('o', act.o)
bind('O', function() host('hz-o-undo'); toast(tr('Took one off')) end)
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
  if st.held and math.abs(st.x - st.held.x) > 5 * st.s then st.held.moved = true end
  if st.drag == 'strip' and st.held.moved then strip.goal = st.held.from - (st.x - st.held.x) end
  if st.drag == 'seek' then st.seek_at = seek_time() end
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
  mp.observe_property(p, 'native', function() make_room(); if st.shown then render() end end)
end
-- Its pictures belong to the engine's other side, which lets go of them a while after the video is gone.
mp.observe_property('path', 'string', function(_, path)
  if strip.path == path then return end
  strip.sig, strip.path, strip.addr = nil, nil, nil
  drop_strip()
end)
mp.observe_property('eof-reached', 'bool', function(_, v)
  -- Not while the bar is held at the very end.
  if v and not st.drag then host('hz-ended', mp.get_property('path') or '') end
end)
-- (While it's paused, only if it's somewhere else now.)
mp.add_periodic_timer(0.25, function()
  if st.shown and mp.get_property('path') and (not mp.get_property_bool('pause') or num('time-pos') ~= st.drawn) then render() end
end)

mp.register_script_message('hz-say', function(text) toast(text) end)

mp.register_script_message('hz-info', function(json)
  local v = utils.parse_json(json)
  if not v then return end
  local go = st.going
  st.going = nil
  if go and (v.went or 0) < go.n then
    for i, t in ipairs(v.tabs) do if t.id == go.id then v.tab, v.title, v.marks, st.going = i, t.name, {}, go end end
  end
  if v.title ~= info.title or v.tab ~= info.tab then strip.hand = 0 end
  local fresh = v.title ~= info.title or v.index ~= info.index or v.tab ~= info.tab or #v.tabs ~= #info.tabs
  info = v
  if v.resumed then toast(tr('Picked up where you left off. Home starts over.')) end
  if fresh then wake() else render() end
end)

mp.register_script_message('hz-cutting', function(v)
  st.cutting = v == 'yes'
  st.toast, st.menu, st.drag, st.held, st.going = nil, nil, nil, nil, nil
  render()
end)

mp.register_script_message('hz-full', function(v)
  st.full = v == 'yes'
  render()
end)
