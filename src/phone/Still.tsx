import { coverUrl, fileUrl, label, type Library, type Row } from '../model';
import { Icon } from '../ui';
import { tr } from '../words';

/** A picture, or a video while it isn't playing: its cover, with a sign that it's a video. */
export function Still({ lib, r, play }: { lib: Library; r: Row; play?: () => void }) {
  const src = r.video ? coverUrl(lib, r) : fileUrl(lib, r);
  return <>{src ? <img src={src} alt="" decoding="sync" draggable={false} /> : <span className="ph-nopic"><Icon name="film" size={48} /></span>}
    {r.video && (play ? <button type="button" className="ph-round big ph-play" aria-label={tr('Play {name}', { name: label(r) })} onPointerDown={(e) => e.stopPropagation()} onClick={play}><Icon name="play" /></button> : <span className="ph-round big ph-play"><Icon name="play" /></span>)}</>;
}
