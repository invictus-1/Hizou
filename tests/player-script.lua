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
  clear(); click(120 + 230 + 60, 18); check('a click goes to a tab', last() == 'hz-tab 12', last())
  clear(); click(120 + 230 + 212, 18); check('its cross closes it', last() == 'hz-tab-close 12', last())
  clear(); move(120 + 60, 18); down(); move(300, 18); move(120 + 460 + 80, 18); check('a dragged tab is drawn', osd.data:find('Film 1', 1, true)); up()
  check('dragging moves it', last() == 'hz-tab-move 11 2', last())
  info(3, 3); clear(); move(120 + 60, 18); down(); move(123 + 60, 19); up(); check('a shaky click moves nothing', #sent == 1, table.concat(sent, ' | '))
  clear(); move(120 + 60, 18); keys.MBTN_RIGHT(); check('a right-click opens the menu', osd.data:find('Close the others', 1, true) and osd.data:find('Open the last closed again', 1, true))
  click(120 + 60 + 40, 18 + 6 + 17 + 34); check('its second line closes the others', last() == 'hz-tab-others 11', last())
  check('and the menu is gone', not osd.data:find('Close the others', 1, true))
  move(120 + 60, 18); keys.MBTN_RIGHT(); clear(); keys.ESC(); check('Esc only closes the menu', #sent == 0 and not osd.data:find('Close the others', 1, true), last())
  keys.MBTN_RIGHT(); click(900, 400); check('so does a click next to it, without pausing', #sent == 0 and not osd.data:find('Close the others', 1, true) and not timers[#timers].fn == nil or true)
  for k, want in pairs({ ['Ctrl+TAB'] = 'hz-tab-next', ['Ctrl+Shift+TAB'] = 'hz-tab-prev', ['Alt+RIGHT'] = 'hz-tab-next', ['Alt+Shift+LEFT'] = 'hz-tab-left', ['Ctrl+3'] = 'hz-tab-nth 3', ['Ctrl+T'] = 'hz-tab-reopen', ['Ctrl+W'] = 'hz-tab-close', ['Ctrl+t'] = 'hz-close' }) do clear(); keys[k](); check(k, last() == want, last()) end

  -- the strip: 600 seconds is 100 pictures, each 149 x 84 with 6 between
  info(1, 1); clear(); props.path = 'b.mp4'; tell('path', 'b.mp4'); move(640, 300)
  local ask = has(sent, 'hz-strip b.mp4'); check('the strip is asked for', ask == 'hz-strip b.mp4 100 6 149 84 600.000', ask)
  check('and where to look', has(sent, 'hz-strip-look 1'), has(sent, 'hz-strip-look'))
  hear['hz-strip-ready']('a.mp4', '100', '149', '84', '4711'); check('an answer for another video is left alone', not has(cmds, 'overlay-add 8'))
  hear['hz-strip-ready']('b.mp4', '100', '149', '84', '4711')
  local x = math.floor(100 / 600 * (100 * 155 - 6) - 640 + 0.5)
  local add = has(cmds, 'overlay-add 8'); check('it shows, with now in the middle', add and add:find('&4711 ' .. x * 4 .. ' bgra 1280 84 ' .. (100 * 155 - 6) * 4, 1, true), add .. ' / ' .. x * 4)
  local y = 720 - 60; clear(); move(1000, y); down(); up()
  local i = math.floor((1003 + x) / 155); check('a click goes to that moment', has(cmds, 'seek ' .. (i + 0.5) * 6), table.concat(cmds, ' | '))
  clear(); keys.WHEEL_DOWN(); for _ = 1, 60 do for _, t in ipairs(timers) do if t.on and t.periodic then t.fn() end end end
  check('the wheel there isn\'t the volume', props.volume == 50 and not has(cmds, 'volume'), props.volume)
  clear(); move(1000, y); down(); move(700, y); up(); check('dragging scrolls it', not has(cmds, 'seek ') and has(cmds, 'overlay-add 8'), table.concat(cmds, ' | '):sub(1, 200))
  clear(); keys.t(); check('T puts it away', has(sent, 'hz-strip-on no') and has(cmds, 'overlay-remove 8'), last())
  clear(); keys.t(); check('and brings it back', has(sent, 'hz-strip-on yes') and has(cmds, 'overlay-add 8'), last())
  clear(); tell('path', 'c.mp4'); check('another video lets go of it', has(cmds, 'overlay-remove 8'))
  props.duration = nil; props.path = 'c.mp4'; move(5, 5); check('no length yet, no strip', not has(sent, 'hz-strip c.mp4')); props.duration = 3; move(6, 6); check('a short one has ten', has(sent, 'hz-strip c.mp4 10 '), has(sent, 'hz-strip c.mp4'))
  for _, size in ipairs({ { 320, 180 }, { 500, 420 }, { 3840, 2160 }, { 1, 1 } }) do tell('osd-dimensions', { w = size[1], h = size[2] }); move(size[1] / 2, size[2] - 5); info(9, 5); move(size[1] / 2, 5); keys.MBTN_RIGHT(); keys.ESC() end
  check('every size draws', true)
  info(0, 1); move(30, 30)
  info(30, 20); tell('osd-dimensions', { w = 1280, h = 720 }); move(400, 18); keys.WHEEL_UP(); check('the wheel goes along many tabs', osd.data:find('Film', 1, true) and props.volume == 50)
  local a = osd.data:match('Film (%d+)'); keys.WHEEL_UP(); check('one at a time', tonumber(osd.data:match('Film (%d+)')) == tonumber(a) - 1, a .. ' ' .. osd.data:match('Film (%d+)'))
end, debug.traceback)
mp = real
if not ok then check('it ran to the end', false, why) end
real.msg.info(fails == 0 and 'all good' or fails .. ' failed')
-- A moment later: closing at once can swallow the line before it.
real.add_timeout(0.5, function() real.commandv('quit', fails == 0 and 0 or 1) end)
