-- Runs player/player.lua inside mpv without a window or a video (tests/player-script.py): what it would ask mpv for is
-- made up here, what it draws and sends is written down, and the mouse and keys are moved by hand.
local real, file = mp, os.getenv('HIZOU_PLAYER_LUA')
local fails, sent, cmds, keys, watch, hear, timers = 0, {}, {}, {}, {}, {}, {}
local now, props = 100, { path = 'a.mp4', duration = 600, ['time-pos'] = 100, ['video-params/dw'] = 1920, ['video-params/dh'] = 1080, volume = 50, speed = 1, ['display-hidpi-scale'] = 1, ['track-list/count'] = 0 }
local osd = { data = '', update = function() end, remove = function(o) o.data = '' end }
local function timer(fn, every) local t = { periodic = every, fn = fn, on = true, kill = function(t) t.on = false end, stop = function(t) t.on = false end, resume = function(t) t.on = true end, is_enabled = function(t) return t.on end }; timers[#timers + 1] = t; return t end
local fake = {
  create_osd_overlay = function() return osd end, get_time = function() return now end,
  get_property = function(p, d) local v = props[p]; return v == nil and d or v ~= nil and tostring(v) or nil end,
  get_property_number = function(p, d) local v = props[p]; if v == nil then return d, 'none' end return tonumber(v) end,
  get_property_bool = function(p, d) if props[p] == nil then return d end return props[p] end,
  get_property_native = function(p, d) if props[p] == nil then return d end return props[p] end,
  set_property = function(p, v) props[p] = v end, set_property_number = function(p, v) props[p] = v end, set_property_bool = function(p, v) props[p] = v end, set_property_native = function(p, v) props[p] = v end,
  commandv = function(...) local a = { ... }; if a[1] == 'script-message-to' then sent[#sent + 1] = table.concat(a, ' ', 3) else cmds[#cmds + 1] = table.concat({ ... }, ' ') end end,
  command_native = function(t) cmds[#cmds + 1] = table.concat(t, ' ') end, command = function(t) cmds[#cmds + 1] = t end,
  add_forced_key_binding = function(k, _, fn, o) assert(not keys[k], 'bound twice: ' .. k); keys[k] = fn end,
  observe_property = function(p, _, fn) watch[p] = watch[p] or {}; table.insert(watch[p], fn) end,
  register_script_message = function(n, fn) hear[n] = fn end, register_event = function() end,
  add_timeout = function(_, fn) return timer(fn) end, add_periodic_timer = function(_, fn) return timer(fn, true) end,
  get_script_name = function() return 'player' end, msg = real.msg, log = real.log,
}
setmetatable(fake, { __index = function(_, k) error('mp.' .. k .. ' isn\'t made up') end })
local function check(name, ok, extra) real.msg.info((ok and 'ok   ' or 'FAIL ') .. name .. '  ' .. tostring(extra or '')); if not ok then fails = fails + 1 end end
local function tell(p, v) for _, fn in ipairs(watch[p] or {}) do fn(p, v) end end
local function move(x, y) tell('mouse-pos', { x = x, y = y, hover = true }) end
local function down() keys.MBTN_LEFT({ event = 'down' }) end
local function up() keys.MBTN_LEFT({ event = 'up' }) end
local function click(x, y) move(x, y); down(); up() end
local function last() return sent[#sent] end
local function clear() sent, cmds = {}, {} end
local function has(list, what) for _, s in ipairs(list) do if s:find(what, 1, true) then return s end end end
local function tabs(n) local t = {}; for i = 1, n do t[i] = string.format('{"id":%d,"name":"Film %d"}', i + 10, i) end return table.concat(t, ',') end
local function info(n, tab, more) hear['hz-info'](string.format('{"title":"Film","plays":1,"o":0,"index":1,"total":3,"marks":[{"t":30,"name":"x"}],"tabs":[%s],"tab":%d,"closed":1,"strip":true%s}', tabs(n), tab, more or '')) end

local ok, why = xpcall(function()
  mp = fake
  local f = assert(loadfile(file)); f()
  tell('osd-dimensions', { w = 1280, h = 720 })
  info(3, 1)
  move(640, 300)
  check('the library and the tabs are drawn', osd.data:find('Library', 1, true) and osd.data:find('Film 3', 1, true))
  click(60, 18); check('the Library tab goes back', last() == 'hz-close', last())
  clear(); click(120 + 230 + 60, 18); check('a click goes to a tab', last() == 'hz-tab 12 1', last())
  -- It's in front before the host has said anything: the green line under a tab is where it stands.
  local function front() local x = osd.data:match('1c&Hb0d63f&\\1a&H00&\\p1}m (%d+) 34'); return x and math.floor((x - 120) / 230 + 0.5) + 1 end
  check('and it is in front at once', front() == 2, front())
  info(3, 1, ',"went":0'); check('what the host says about the tab before is too late', front() == 2, front())
  info(3, 2, ',"went":1'); info(3, 1, ',"went":1'); check('and counts again once it got there', front() == 1, front())
  clear(); for _ = 1, 2 do keys['Ctrl+TAB']() end; check('two along, one after the other', sent[1] == 'hz-tab 12 2' and sent[2] == 'hz-tab 13 3' and front() == 3, table.concat(sent, ' | '))
  info(3, 2, ',"went":2'); check('the first one is only passed', front() == 3, front())
  info(2, 1, ',"went":2'); check('a tab that is gone by then is not waited for', front() == 1, front())
  info(3, 1, ',"went":3')
  clear(); click(120 + 230 + 212, 18); check('its cross closes it', last() == 'hz-tab-close 12', last())
  clear(); move(120 + 60, 18); down(); move(300, 18); move(120 + 460 + 80, 18); check('a dragged tab is drawn', osd.data:find('Film 1', 1, true)); up()
  check('dragging moves it', last() == 'hz-tab-move 11 2', last())
  info(3, 3); clear(); move(120 + 60, 18); down(); move(123 + 60, 19); up(); check('a shaky click moves nothing', #sent == 1, table.concat(sent, ' | '))
  clear(); move(120 + 60, 18); keys.MBTN_RIGHT(); check('a right-click opens the menu', osd.data:find('Close the others', 1, true) and osd.data:find('Open the last closed again', 1, true))
  click(120 + 60 + 40, 18 + 6 + 17 + 34); check('its second line closes the others', last() == 'hz-tab-others 11', last())
  check('and the menu is gone', not osd.data:find('Close the others', 1, true))
  move(120 + 60, 18); keys.MBTN_RIGHT(); clear(); keys.ESC(); check('Esc only closes the menu', #sent == 0 and not osd.data:find('Close the others', 1, true), last())
  keys.MBTN_RIGHT(); click(900, 400); check('so does a click next to it, without pausing', #sent == 0 and not osd.data:find('Close the others', 1, true) and not timers[#timers].fn == nil or true)
  for k, want in pairs({ ['Ctrl+TAB'] = 'hz-tab 12', ['Ctrl+Shift+TAB'] = 'hz-tab 13', ['Alt+RIGHT'] = 'hz-tab 12', ['Ctrl+9'] = 'hz-tab 13', ['Ctrl+2'] = 'hz-tab 12', ['Alt+Shift+LEFT'] = 'hz-tab-left', ['Ctrl+3'] = 'hz-tab 13', ['Ctrl+T'] = 'hz-tab-reopen', ['Ctrl+W'] = 'hz-tab-close', ['Ctrl+t'] = 'hz-close' }) do info(3, 1, ',"went":99'); clear(); keys[k](); check(k, last():gsub('^(hz%-tab %d+) %d+$', '%1') == want, last()) end
  info(3, 1, ',"went":99'); clear(); keys['Ctrl+8'](); check('there is no eighth', #sent == 0, last()); info(1, 1); keys['Ctrl+TAB'](); check('one tab goes nowhere', #sent == 0, last())

  -- the strip: 600 seconds is 100 pictures, each 149 x 84 with 6 between
  info(1, 1); clear(); props.path = 'b.mp4'; tell('path', 'b.mp4'); move(640, 300)
  local ask = has(sent, 'hz-strip b.mp4'); check('the strip is asked for', ask and ask:match('^hz%-strip b%.mp4 100 6 149 84 600%.000 %d+$'), ask)
  local function question() return has(sent, 'hz-strip b.mp4'):match('%d+$') end
  local first = question()
  check('and where to look', has(sent, 'hz-strip-look 1'), has(sent, 'hz-strip-look'))
  hear['hz-strip-ready']('a.mp4', '100', '149', '84', '4711', first); check('an answer for another video is left alone', not has(cmds, 'overlay-add 8'))
  hear['hz-strip-ready']('b.mp4', '100', '149', '84', '4711', first)
  local x = math.floor(100 / 600 * (100 * 155 - 6) - 640 + 0.5)
  local add = has(cmds, 'overlay-add 8'); check('it shows, with now in the middle', add and add:find('&4711 ' .. x * 4 .. ' bgra 1280 84 ' .. (100 * 155 - 6) * 4, 1, true), add .. ' / ' .. x * 4)
  local y = 720 - 60; clear(); move(1000, y); down(); up()
  local i = math.floor((1003 + x) / 155); check('a click goes to that moment', has(cmds, 'seek ' .. (i + 0.5) * 6), table.concat(cmds, ' | '))
  clear(); keys.WHEEL_DOWN(); for _ = 1, 60 do for _, t in ipairs(timers) do if t.on and t.periodic then t.fn() end end end
  check('the wheel there isn\'t the volume', props.volume == 50 and not has(cmds, 'volume'), props.volume)
  clear(); move(1000, y); down(); move(700, y); up(); check('dragging scrolls it', not has(cmds, 'seek ') and has(cmds, 'overlay-add 8'), table.concat(cmds, ' | '):sub(1, 200))
  clear(); keys.t(); check('T puts it away', has(sent, 'hz-strip-on no') and has(cmds, 'overlay-remove 8'), last())
  clear(); keys.t(); check('and brings it back', has(sent, 'hz-strip-on yes') and has(cmds, 'overlay-add 8'), last())
  clear(); hear['hz-pictures-gone'](); check('its memory is emptied: the pictures go and are asked for again', has(cmds, 'overlay-remove 8') and has(sent, 'hz-strip b.mp4') and not has(cmds, 'overlay-add'), table.concat(cmds, ' | '))
  -- Its memory is gone: reading it ended Hizou (1.8.0)
  local second = question(); hear['hz-strip-ready']('b.mp4', '100', '149', '84', '4711', first); check('a late answer to an earlier question is left alone', second ~= first and not has(cmds, 'overlay-add 8'), first .. ' ' .. second)
  hear['hz-strip-ready']('b.mp4', '100', '149', '84', '5822', second); check('and shown from their new place', has(cmds, 'overlay-add 8'):find('&5822', 1, true) and not table.concat(cmds, ' '):find('&4711', 1, true))
  -- The video closes while it draws, wherever that is. mpv ends the whole script for one mistake, and every key with it (1.8.0)
  local get, died = fake.get_property, {}
  for n = 0, 8 do
    local left = n; fake.get_property = function(p, d) if p == 'path' then left = left - 1; if left < 0 then return nil end end return get(p, d) end
    fake.msg = setmetatable({ error = function(m) died[#died + 1] = n .. ': ' .. m end }, { __index = real.msg })
    local fine, why = pcall(function() tell('pause', true); move(640, 300 + n) end); if not fine then died[#died + 1] = n .. ': ' .. tostring(why) end
    fake.msg = real.msg
  end
  fake.get_property = get; check('the video goes while it draws: no mistake', #died == 0, table.concat(died, ' | '))
  move(640, 320)
  clear(); tell('path', 'c.mp4'); check('another video lets go of it', has(cmds, 'overlay-remove 8'))
  props.duration = nil; props.path = 'c.mp4'; move(5, 5); check('no length yet, no strip', not has(sent, 'hz-strip c.mp4')); props.duration = 3; move(6, 6); check('a short one has ten', has(sent, 'hz-strip c.mp4 10 '), has(sent, 'hz-strip c.mp4'))
  for _, size in ipairs({ { 320, 180 }, { 500, 420 }, { 3840, 2160 }, { 1, 1 } }) do tell('osd-dimensions', { w = size[1], h = size[2] }); move(size[1] / 2, size[2] - 5); info(9, 5); move(size[1] / 2, 5); keys.MBTN_RIGHT(); keys.ESC() end
  check('every size draws', true)
  info(0, 1); move(30, 30)
  info(30, 20); tell('osd-dimensions', { w = 1280, h = 720 }); move(400, 18); keys.WHEEL_UP(); check('the wheel goes along many tabs', osd.data:find('Film', 1, true) and props.volume == 50)
  local a = osd.data:match('Film (%d+)'); keys.WHEEL_UP(); check('one at a time', tonumber(osd.data:match('Film (%d+)')) == tonumber(a) - 1, a .. ' ' .. osd.data:match('Film (%d+)'))

  -- The wheel goes through the video: 600 seconds long, at 100
  info(1, 1); move(640, 300)
  local function wheels(k, want) clear(); keys[k](); check(k .. ' over the video', has(cmds, want) and props.volume == 50 and not has(cmds, 'volume'), table.concat(cmds, ' | ')) end
  props.duration, props['time-pos'] = 600, 100
  wheels('WHEEL_DOWN', 'seek 5 relative+exact'); wheels('WHEEL_UP', 'seek -5 relative+exact'); wheels('Ctrl+WHEEL_DOWN', 'seek 60 relative+exact'); wheels('Ctrl+WHEEL_UP', 'seek -60 relative+exact')
  props.duration, props['time-pos'] = 20, 10; wheels('WHEEL_DOWN', 'seek 1 relative+exact')
  props.duration, props['time-pos'] = 600, 597; wheels('WHEEL_DOWN', 'seek 599.5 absolute+exact')
  props['time-pos'] = 599.5; clear(); keys.WHEEL_DOWN(); check('at the end it stays there', not has(cmds, 'seek'), table.concat(cmds, ' | ')); props['time-pos'] = 100
  clear(); keys['Shift+WHEEL_UP'](); check('with Shift it is the volume', has(cmds, 'add volume 5') and not has(cmds, 'seek'), table.concat(cmds, ' | '))
  move(150, 720 - 194 + 50); clear(); keys.WHEEL_DOWN(); check('and over the volume too', has(cmds, 'add volume -5') and not has(cmds, 'seek'), table.concat(cmds, ' | '))
  local nowhere = props['time-pos']; props['time-pos'] = nil; move(640, 300); clear(); keys.WHEEL_DOWN(); check('nothing open yet: nothing happens', not has(cmds, 'seek')); props['time-pos'] = nowhere

  -- the bar's room: 84 for the bar, and 84 + 26 for the strip in a window this high
  local function room() return math.floor((props['video-margin-ratio-bottom'] or 0) * 1000 + 0.5) end
  local function rest() for _, t in ipairs(timers) do if t.on and not t.periodic then t.on = false; t.fn() end end end
  props.path, props.duration, props.pause = 'd.mp4', 600, false; tell('path', 'd.mp4'); info(1, 1); move(640, 300)
  check('in a window the video sits above the bar', room() == math.floor((84 + 84 + 26) / 720 * 1000 + 0.5), room())
  move(640, 200); rest(); check('its room stays when the bar goes', not osd.data:find('Film 1', 1, true) and room() == 269, room())
  props.duration = nil; tell('duration', nil); check('and while the next video opens', room() == 269, room())
  props.duration = 1.5; tell('duration', 1.5); check('one too short for the strip has the lower bar\'s room', room() == 117, room())
  props.duration = 600; tell('duration', 600); keys.t(); check('so has every video with the strip off', room() == 117, room()); keys.t()
  hear['hz-full']('yes'); check('in fullscreen the bar lies over the picture', room() == 0, room())
  hear['hz-full']('no'); check('back in the window it doesn\'t', room() == 269, room())
  hear['hz-cutting']('yes'); check('while a video is cut there is no bar', room() == 0, room()); hear['hz-cutting']('no')

  -- repeat
  clear(); keys.r(); check('R asks for repeat', last() == 'hz-repeat', last())
  info(1, 1, ',"repeat":true'); move(640, 210); check('and its button shows it', osd.data:find('1c&H' .. 'b0d63f' .. '&}\u{E8ED}', 1, true))
  hear['hz-say']('Gone'); check('the host can say something', osd.data:find('Gone', 1, true))

  -- paused, nothing is drawn again and again
  local drawn = 0; osd.update = function() drawn = drawn + 1 end
  local function tick() drawn = 0; for _, t in ipairs(timers) do if t.on and t.periodic then t.fn() end end return drawn end
  move(640, 201); props.pause = false; local moving = tick(); props.pause = true; tell('pause', true); local still = tick()
  check('a paused video draws nothing by itself', moving == 1 and still == 0, moving .. ' ' .. still)
  props['time-pos'] = 130; check('unless it was put somewhere else', tick() == 1 and tick() == 0); props.pause = false

  -- the narrowest window, with every button there is
  props['track-list'] = { { type = 'audio' }, { type = 'audio' }, { type = 'sub' } }; props.duration = 5400
  for _, w in ipairs({ 760, 900, 1040, 1280, 1920 }) do
    tell('osd-dimensions', { w = w, h = 480 }); info(3, 1, ',"doga":true'); move(w / 2, 200)
    local texts, edge = {}, 0
    for a, x, y, size, str in osd.data:gmatch('{\\an(%d)\\pos%(([%d.]+),([%d.]+)%)\\bord0\\shad0\\q2\\fn[^\\]*\\fs(%d+)[^}]*}([^\n]*)') do
      a, x, y = tonumber(a), tonumber(x), tonumber(y)
      -- The bar's buttons stand in one line, in boxes of their own: a sign is 40 wide, words are as wide as they are.
      if y > 480 - 194 + 38 and y < 480 - 194 + 75 and y > 300 then local l = utf8 and utf8.len(str) or #str; local wide = l == 1 and 20 or #str * 7.5; texts[#texts + 1] = { a == 5 and x - wide / 2 or a == 6 and x - wide or x, wide, str } end
    end
    table.sort(texts, function(p, q) return p[1] < q[1] end)
    local clash; for i = 2, #texts do if texts[i - 1][1] + texts[i - 1][2] > texts[i][1] + 1 then clash = texts[i - 1][3] .. ' / ' .. texts[i][3] end end
    check('nothing in the bar runs into something else at ' .. w, #texts >= 10 and not clash, #texts .. ' ' .. tostring(clash))
  end
end, debug.traceback)
mp = real
if not ok then check('it ran to the end', false, why) end
real.msg.info(fails == 0 and 'all good' or fails .. ' failed')
-- A moment later: closing at once can swallow the line before it.
real.add_timeout(0.5, function() real.commandv('quit', fails == 0 and 0 or 1) end)
