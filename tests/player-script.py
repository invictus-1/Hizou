"""The player's script, tested inside mpv without a window: python tests/player-script.py <libmpv-2.dll>"""
import ctypes, os, sys, time
here = os.path.dirname(os.path.abspath(__file__))
os.environ['HIZOU_PLAYER_LUA'] = os.path.join(here, '..', 'src-tauri', 'player', 'player.lua')
os.putenv('HIZOU_PLAYER_LUA', os.environ['HIZOU_PLAYER_LUA'])
m = ctypes.CDLL(os.path.abspath(sys.argv[1]))
m.mpv_create.restype = ctypes.c_void_p
for f in ('mpv_set_option_string', 'mpv_initialize', 'mpv_request_log_messages', 'mpv_wait_event', 'mpv_terminate_destroy'): getattr(m, f).argtypes = None
class Event(ctypes.Structure): _fields_ = [('id', ctypes.c_int), ('error', ctypes.c_int), ('user', ctypes.c_uint64), ('data', ctypes.c_void_p)]
class Log(ctypes.Structure): _fields_ = [('prefix', ctypes.c_char_p), ('level', ctypes.c_char_p), ('text', ctypes.c_char_p), ('n', ctypes.c_int)]
m.mpv_wait_event.restype = ctypes.POINTER(Event)
h = ctypes.c_void_p(m.mpv_create())
for k, v in {'vo': 'null', 'ao': 'null', 'idle': 'yes', 'config': 'no', 'osc': 'no', 'load-scripts': 'no', 'scripts': os.path.join(here, 'player-script.lua')}.items():
    m.mpv_set_option_string(h, k.encode(), v.encode())
m.mpv_request_log_messages(h, b'info'); assert m.mpv_initialize(h) == 0
end, good = time.time() + 30, False
while time.time() < end:
    e = m.mpv_wait_event(h, ctypes.c_double(0.5)).contents
    if e.id == 2:
        t = ctypes.cast(e.data, ctypes.POINTER(Log)).contents.text.decode('utf-8', 'replace').rstrip(); print(t, flush=True); good |= t == 'all good'
    if e.id == 1: break
sys.exit(0 if good else 1)
