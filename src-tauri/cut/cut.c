/* Cutting videos without making them again: whole compressed pieces are copied, in order, into a new
 * video. Trimming is one piece, cutting out the middle is two, joining is one from each video.
 *
 * A piece can only begin where the video has a whole picture (a keyframe), and only end where every
 * picture shown before that moment has been stored before every one shown after it. `hz_points` finds
 * those places and `hz_cut` refuses any other. So nothing that was cut away is in the new file: no
 * hidden lead-in that a player only skips, no chapters, no small cover picture, no other data.
 *
 * Reading and writing go through what Rust gives (src/cut.rs). FFmpeg opens no files and no addresses
 * here: it was built without any way to.
 */
#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/display.h>
#include <libavutil/intreadwrite.h>
#include <libavutil/mem.h>
#include <string.h>

#define API __attribute__((visibility("hidden")))
#ifdef _MSC_VER
#undef API
#define API
#endif

enum { HZ_OK = 0, HZ_KIND = -1, HZ_BAD = -2, HZ_POINT = -3, HZ_MATCH = -4, HZ_STOPPED = -5, HZ_WRITE = -6, HZ_MEMORY = -7, HZ_TRACKS = -8, HZ_TURN = -9, HZ_LATE = -10 };
enum { MP4 = 1, MOV, MKV, WEBM, TS };
enum { MOST_TRACKS = 32, AHEAD = 20, MOST_PACKETS = 1 << 22 };

static const AVRational US = { 1, 1000000 };

typedef struct {
    void *who;
    int (*read)(void *, uint8_t *, int);        /* bytes read, 0 at the end, below 0 if it went wrong */
    int (*write)(void *, const uint8_t *, int); /* bytes written, or below 0 */
    int64_t (*seek)(void *, int64_t);           /* from the start */
    int64_t size;
} HzIo;

typedef struct {
    HzIo to;
    int64_t at;
} Door;

typedef struct {
    AVFormatContext *f;
    AVIOContext *pb;
    Door door;
    int video;
    /* How many tracks there were when it was opened, at most MOST_TRACKS. **FFmpeg adds more while it reads**
     * if a TS file has them further on (recorded TV does), so `nb_streams` is never used for our own lists. */
    int tracks;
    int64_t start; /* what players call 0:00, in microseconds */
    int kind;
} HzSrc;

typedef struct {
    int64_t dur;
    int32_t kind, w, h, turn, sounds, subs, wide, video;
} HzInfo;

/* A place, in microseconds from the beginning: where a piece can begin, end, or both. `start` is 2 if a
 * piece that begins there can also come after another one. */
typedef struct {
    int64_t at;
    int32_t start, end;
} HzPoint;

/* From `from` (a place to begin) up to `to` (a place to end). */
typedef struct {
    HzSrc *src;
    int64_t from, to;
} HzPiece;

typedef struct {
    int32_t kind, turn, mute;
    void *who;
    int (*go)(void *, int64_t); /* how many microseconds are done; 0 to stop */
} HzHow;

/* What went into a video, or what is in one: the same numbers if it came out whole. */
typedef struct {
    int64_t packets, bytes, first, last;
    uint64_t sum;
} HzTrack;
typedef struct {
    int32_t tracks, hidden; /* sound and picture only; pictures in the file that are never shown */
    HzTrack track[MOST_TRACKS];
} HzSum;

/* ---------- reading and writing ---------- */

static int door_read(void *d, uint8_t *b, int n) {
    Door *x = d;
    int k = x->to.read(x->to.who, b, n);
    if (k > 0) x->at += k;
    return k > 0 ? k : k == 0 ? AVERROR_EOF : AVERROR(EIO);
}
static int door_write(void *d, const uint8_t *b, int n) {
    Door *x = d;
    if (x->to.write(x->to.who, b, n) != n) return AVERROR(EIO);
    x->at += n;
    if (x->at > x->to.size) x->to.size = x->at;
    return n;
}
static int64_t door_seek(void *d, int64_t to, int whence) {
    Door *x = d;
    whence &= ~AVSEEK_FORCE;
    if (whence == AVSEEK_SIZE) return x->to.size;
    if (whence == SEEK_CUR) to += x->at;
    else if (whence == SEEK_END) to += x->to.size;
    else if (whence != SEEK_SET) return AVERROR(EINVAL);
    if (to < 0 || x->to.seek(x->to.who, to) != to) return AVERROR(EIO);
    return x->at = to;
}
static AVIOContext *door(Door *d, HzIo io, int write) {
    const int size = 1 << 18;
    uint8_t *b = av_malloc(size);
    d->to = io;
    d->at = 0;
    AVIOContext *pb = b ? avio_alloc_context(b, size, write, d, write ? NULL : door_read, write ? door_write : NULL, door_seek) : NULL;
    if (!pb) av_free(b);
    return pb;
}
static void door_shut(AVIOContext **pb) {
    if (*pb) av_freep(&(*pb)->buffer);
    avio_context_free(pb);
}

/* A video that says it needs other files doesn't get them. */
static int no_others(AVFormatContext *f, AVIOContext **pb, const char *url, int flags, AVDictionary **o) {
    (void)f, (void)pb, (void)url, (void)flags, (void)o;
    return AVERROR(EPERM);
}
/* FFmpeg's own messages can name what's in a file. Nobody needs them here. */
static void silent(void *a, int b, const char *c, va_list d) { (void)a, (void)b, (void)c, (void)d; }

API void hz_close(HzSrc *s) {
    if (!s) return;
    avformat_close_input(&s->f);
    door_shut(&s->pb);
    av_free(s);
}

static const int32_t *matrix_of(const AVCodecParameters *p) {
    const AVPacketSideData *d = av_packet_side_data_get(p->coded_side_data, p->nb_coded_side_data, AV_PKT_DATA_DISPLAYMATRIX);
    return d && d->size >= 9 * 4 ? (const int32_t *)d->data : NULL;
}
/* Clockwise, in quarters. */
static int turn_of(const AVCodecParameters *p) {
    const int32_t *m = matrix_of(p);
    double a = m ? av_display_rotation_get(m) : 0;
    if (a != a) return 0;
    return ((int)(a < 0 ? -a / 90 + 0.5 : -a / 90 - 0.5) % 4 + 4) % 4;
}

API int hz_open(HzIo io, HzSrc **out) {
    av_log_set_callback(silent);
    *out = NULL;
    HzSrc *s = av_mallocz(sizeof *s);
    AVDictionary *o = NULL;
    int r = HZ_MEMORY;
    if (!s || !(s->pb = door(&s->door, io, 0)) || !(s->f = avformat_alloc_context())) goto bad;
    s->f->pb = s->pb;
    s->f->io_open = no_others;
    s->f->flags |= AVFMT_FLAG_CUSTOM_IO;
    r = avformat_open_input(&s->f, "", NULL, &o);
    if (r < 0) { r = r == AVERROR_INVALIDDATA ? HZ_KIND : HZ_BAD; goto bad; }
    r = HZ_BAD;
    if (avformat_find_stream_info(s->f, NULL) < 0) goto bad;
    s->video = -1;
    for (unsigned i = 0; i < s->f->nb_streams; i++) {
        AVStream *t = s->f->streams[i];
        if (t->codecpar->codec_type != AVMEDIA_TYPE_VIDEO || t->disposition & (AV_DISPOSITION_ATTACHED_PIC | AV_DISPOSITION_TIMED_THUMBNAILS)) continue;
        if (s->video >= 0) { r = HZ_TRACKS; goto bad; }
        s->video = i;
    }
    r = HZ_KIND;
    if (s->video < 0 || s->f->nb_streams > MOST_TRACKS) goto bad;
    if (s->f->streams[s->video]->codecpar->codec_id == AV_CODEC_ID_NONE) goto bad;
    s->tracks = (int)s->f->nb_streams;
    const char *n = s->f->iformat->name;
    if (strstr(n, "mp4")) {
        AVDictionaryEntry *b = av_dict_get(s->f->metadata, "major_brand", NULL, 0);
        s->kind = b && !strcmp(b->value, "qt  ") ? MOV : MP4;
    } else if (strstr(n, "matroska")) {
        s->kind = MKV; /* or WebM, which its name tells */
    } else if (strstr(n, "mpegts")) {
        s->kind = TS;
    } else goto bad;
    s->start = s->f->start_time == AV_NOPTS_VALUE ? 0 : s->f->start_time;
    *out = s;
    return HZ_OK;
bad:
    av_dict_free(&o);
    hz_close(s);
    return r;
}

static int counts(const AVStream *t);

API void hz_info(const HzSrc *s, HzInfo *i) {
    const AVCodecParameters *p = s->f->streams[s->video]->codecpar;
    memset(i, 0, sizeof *i);
    i->dur = s->f->duration == AV_NOPTS_VALUE ? 0 : s->f->duration;
    i->kind = s->kind;
    i->w = p->width;
    i->h = p->height;
    i->turn = turn_of(p);
    AVRational sar = av_guess_sample_aspect_ratio(s->f, s->f->streams[s->video], NULL);
    for (int k = 0; k < s->video; k++) i->video += counts(s->f->streams[k]);
    i->wide = sar.num > 0 && sar.den > 0 ? (int)av_rescale(p->width, sar.num, sar.den) : p->width;
    for (int k = 0; k < s->tracks; k++) {
        i->sounds += s->f->streams[k]->codecpar->codec_type == AVMEDIA_TYPE_AUDIO;
        i->subs += s->f->streams[k]->codecpar->codec_type == AVMEDIA_TYPE_SUBTITLE;
    }
}

/* "hvc1" says that what's needed to read the pictures is in the file's head. So it has to be: one of each. */
API void hz_apple(HzSrc *s) {
    AVCodecParameters *p = s->f->streams[s->video]->codecpar;
    const uint8_t *e = p->extradata;
    int n = p->extradata_size, at = 23, has = 0;
    if (p->codec_id != AV_CODEC_ID_HEVC || n < 23 || e[0] != 1) return;
    for (int k = 0; k < e[22] && at + 3 <= n; k++) {
        int kind = e[at] & 63, many = e[at + 1] << 8 | e[at + 2];
        at += 3;
        for (int j = 0; j < many && at + 2 <= n; j++) {
            int size = e[at] << 8 | e[at + 1];
            if (size > n - at - 2) return;
            if (size && kind >= 32 && kind <= 34) has |= 1 << (kind - 32);
            at += 2 + size;
        }
    }
    if (has == 7) p->codec_tag = MKTAG('h', 'v', 'c', '1');
}

/* ---------- where it can be cut ---------- */

static int64_t time_of(const HzSrc *s, const AVStream *t, int64_t ts) {
    return av_rescale_q(ts, t->time_base, US) - s->start;
}

/* To a keyframe at or before `at`, or to the beginning. */
static int go_to(HzSrc *s, int64_t at) {
    AVStream *t = s->f->streams[s->video];
    /* The index may be by the time of storing, which is a little earlier than that of showing. */
    for (int64_t back = 0; at > back; back = back ? back * 4 : 1000000) {
        AVPacket *p = av_packet_alloc();
        if (!p) return HZ_MEMORY;
        int r = av_seek_frame(s->f, s->video, av_rescale_q(at - back + s->start, US, t->time_base), AVSEEK_FLAG_BACKWARD), fits = 0;
        while (r >= 0 && (r = av_read_frame(s->f, p)) >= 0) {
            int video = p->stream_index == s->video;
            if (video) fits = p->flags & AV_PKT_FLAG_KEY && p->pts != AV_NOPTS_VALUE && time_of(s, t, p->pts) <= at;
            av_packet_unref(p);
            if (video) break;
        }
        av_packet_free(&p);
        if (fits) {
            /* Once more, so that packet is read again. */
            if (av_seek_frame(s->f, s->video, av_rescale_q(at - back + s->start, US, t->time_base), AVSEEK_FLAG_BACKWARD) < 0) return HZ_BAD;
            return HZ_OK;
        }
        if (back > INT64_MAX / 8) break;
    }
    /* From the very beginning: a TS file by place (by time, it would miss the first pictures). */
    if (s->kind == TS) return av_seek_frame(s->f, -1, 0, AVSEEK_FLAG_BYTE) >= 0 ? HZ_OK : HZ_BAD;
    return av_seek_frame(s->f, s->video, t->start_time == AV_NOPTS_VALUE ? 0 : t->start_time, AVSEEK_FLAG_BACKWARD) >= 0 || av_seek_frame(s->f, -1, s->start, AVSEEK_FLAG_BACKWARD) >= 0 ? HZ_OK : HZ_BAD;
}

static void only(HzSrc *s, int video) {
    for (unsigned i = 0; i < s->f->nb_streams; i++) s->f->streams[i]->discard = video && (int)i != s->video ? AVDISCARD_ALL : AVDISCARD_DEFAULT;
}

/* Goes through the parts of an H.264 or HEVC picture. H.264: is it one after which nothing before it is
 * needed any more (IDR)? Others only start well at the beginning of a video. HEVC has those too, but there
 * it's enough to say so: with `mend`, a CRA picture becomes a BLA one, which means "what came before this
 * is gone". Decoders would otherwise count on from the pictures before it and show them out of order. */
static int clean(const AVStream *t, uint8_t *d, int n, int mend) {
    const AVCodecParameters *c = t->codecpar;
    int h264 = c->codec_id == AV_CODEC_ID_H264, hevc = c->codec_id == AV_CODEC_ID_HEVC, idr = 0;
    if (!h264 && !hevc) return 1;
    /* Each part has its length before it (MP4, MKV), or 0 0 1 (TS). */
    int size = c->extradata_size > (h264 ? 4 : 21) && c->extradata[0] == 1 ? (c->extradata[h264 ? 4 : 21] & 3) + 1 : 0;
    for (int i = 0; i < n;) {
        int64_t next = n;
        if (size) {
            int64_t len = 0;
            if (i + size >= n) break;
            for (int k = 0; k < size; k++) len = len << 8 | d[i + k];
            i += size;
            next = i + len;
            if (len < 1 || next > n) break;
        } else {
            while (i + 3 < n && (d[i] || d[i + 1] || d[i + 2] != 1)) i++;
            i += 3;
            if (i >= n) break;
            next = i + 1;
        }
        if (h264 && (d[i] & 31) == 5) idr = 1;
        if (hevc && (d[i] >> 1 & 63) == 21 && mend) d[i] = (d[i] & 0x81) | 16 << 1;
        i = (int)next;
    }
    return hevc || idr;
}

typedef struct { int64_t at, till; int key; } Pic;

/* The places between `from` and `to`, and at least one of each kind before and after if there is one.
 * In order. Returns how many. */
API int hz_points(HzSrc *s, int64_t from, int64_t to, HzPoint *out, int most) {
    AVStream *t = s->f->streams[s->video];
    Pic *a = NULL;
    int n = 0, room = 0, after = 0, end = 0, made = 0;
    AVPacket *p = av_packet_alloc();
    if (!p) return HZ_MEMORY;
    only(s, 1);
    int r = go_to(s, from);
    while (r >= 0) {
        int k = av_read_frame(s->f, p);
        if (k == AVERROR_EOF) { end = 1; break; }
        if (k < 0) { r = HZ_BAD; break; }
        if (p->stream_index != s->video || p->flags & AV_PKT_FLAG_DISCARD) { av_packet_unref(p); continue; }
        if (p->pts == AV_NOPTS_VALUE) { r = HZ_KIND; break; }
        if (n == room) {
            room = room ? room * 2 : 1024;
            Pic *b = room > MOST_PACKETS ? NULL : av_realloc_array(a, room, sizeof *a);
            if (!b) { r = HZ_MEMORY; break; }
            a = b;
        }
        a[n] = (Pic){ time_of(s, t, p->pts), time_of(s, t, p->pts + FFMAX(p->duration, 0)), p->flags & AV_PKT_FLAG_KEY ? 1 + clean(t, p->data, p->size, 0) : 0 };
        /* Far enough: past a keyframe after `to`, and past what could still belong before it. */
        if (after) after++;
        else if (a[n].key && a[n].at >= to) after = 1;
        n++;
        av_packet_unref(p);
        if (after > AHEAD) break;
    }
    av_packet_free(&p);
    only(s, 0);
    if (r < 0) { av_free(a); return r; }
    int64_t before = INT64_MIN, last = INT64_MIN;
    for (int i = 0; i <= n && made < most; i++) {
        /* Everything up to here is shown before everything from here on. */
        int64_t next = INT64_MAX;
        for (int k = i; k < n && k < i + AHEAD; k++) next = FFMIN(next, a[k].at);
        int sure = end || i + AHEAD <= n, can_end = 0;
        int64_t at = i < n ? next : last;
        if (i > 0 && sure) can_end = i == n ? end : before < next;
        int can_start = i < n && a[i].key;
        if (i < n) {
            before = FFMAX(before, a[i].at);
            last = FFMAX(last, a[i].till);
        }
        /* A keyframe may have pictures after it that are shown before it. They're left out, so the two
         * times aren't the same. */
        if (can_end) out[made++] = (HzPoint){ at, 0, 1 };
        if (can_start && made < most) {
            if (can_end && at == a[i].at) out[made - 1].start = a[i].key;
            else out[made++] = (HzPoint){ a[i].at, a[i].key, 0 };
        }
    }
    av_free(a);
    /* Nearly in order already. */
    for (int i = 1; i < made; i++)
        for (int k = i; k > 0 && out[k].at < out[k - 1].at; k--) { HzPoint x = out[k]; out[k] = out[k - 1]; out[k - 1] = x; }
    return made;
}

/* ---------- counting ---------- */

static void count(HzTrack *t, const AVPacket *p, int64_t at) {
    if (!t->packets) t->sum = 0xcbf29ce484222325ULL;
    for (int i = 0; i < p->size; i++) t->sum = (t->sum ^ p->data[i]) * 0x100000001b3ULL;
    if (!t->packets || at < t->first) t->first = at;
    if (!t->packets || at > t->last) t->last = at;
    t->packets++;
    t->bytes += p->size;
}

static int counts(const AVStream *t) {
    return t->codecpar->codec_type == AVMEDIA_TYPE_AUDIO || t->codecpar->codec_type == AVMEDIA_TYPE_VIDEO;
}

/* A track that wasn't there at the beginning. Without it the new video would miss something nobody was told
 * about, so such a video isn't cut. */
static int late(const HzSrc *s, const AVPacket *p, int mute) {
    const AVStream *t = s->f->streams[p->stream_index];
    return p->stream_index >= s->tracks && (counts(t) || t->codecpar->codec_type == AVMEDIA_TYPE_SUBTITLE) && !(mute && t->codecpar->codec_type == AVMEDIA_TYPE_AUDIO);
}

/* Reads a whole video and says what's in it. */
API int hz_sum(HzSrc *s, HzSum *out, void *who, int (*go)(void *, int64_t)) {
    int track[MOST_TRACKS], r = HZ_OK, began = 0;
    AVPacket *p = av_packet_alloc();
    memset(out, 0, sizeof *out);
    if (!p) return HZ_MEMORY;
    only(s, 0);
    for (int i = 0; i < s->tracks; i++) track[i] = counts(s->f->streams[i]) ? out->tracks++ : -1;
    for (;;) {
        int k = av_read_frame(s->f, p);
        if (k == AVERROR_EOF) break;
        if (k < 0) { r = HZ_BAD; break; }
        AVStream *t = s->f->streams[p->stream_index];
        if (late(s, p, 0)) { r = HZ_LATE; break; }
        if (p->stream_index < s->tracks && track[p->stream_index] >= 0) {
            int64_t at = time_of(s, t, p->pts == AV_NOPTS_VALUE ? p->dts : p->pts);
            if (p->stream_index == s->video) {
                /* It must begin with a whole picture, and show every one. */
                if (p->flags & AV_PKT_FLAG_DISCARD || (!began && !(p->flags & AV_PKT_FLAG_KEY))) out->hidden++;
                began = 1;
                if (go && !go(who, at)) { r = HZ_STOPPED; break; }
            }
            count(&out->track[track[p->stream_index]], p, at);
        }
        av_packet_unref(p);
    }
    av_packet_free(&p);
    return r;
}

/* ---------- cutting ---------- */

static int same_bytes(const uint8_t *a, int n, const uint8_t *b, int m) { return n == m && (!n || !memcmp(a, b, n)); }

/* Can what comes after it in the same track be played with the same settings? */
static int fits(const AVStream *x, const AVStream *y) {
    const AVCodecParameters *a = x->codecpar, *b = y->codecpar;
    if (a->codec_type != b->codec_type || a->codec_id != b->codec_id || !same_bytes(a->extradata, a->extradata_size, b->extradata, b->extradata_size)) return 0;
    if (a->codec_type == AVMEDIA_TYPE_VIDEO)
        return a->width == b->width && a->height == b->height && a->format == b->format && a->profile == b->profile && a->color_trc == b->color_trc && a->color_primaries == b->color_primaries
            && a->color_space == b->color_space && a->color_range == b->color_range && turn_of(a) == turn_of(b) && !av_cmp_q(a->sample_aspect_ratio.num ? a->sample_aspect_ratio : (AVRational){ 1, 1 }, b->sample_aspect_ratio.num ? b->sample_aspect_ratio : (AVRational){ 1, 1 });
    if (a->codec_type == AVMEDIA_TYPE_AUDIO) return a->sample_rate == b->sample_rate && a->ch_layout.nb_channels == b->ch_layout.nb_channels && a->profile == b->profile;
    return 1;
}

static int wanted(const AVStream *t, const HzSrc *s, const HzHow *how, const AVOutputFormat *of) {
    const AVCodecParameters *p = t->codecpar;
    if (t->index == s->video) return 1;
    if (p->codec_type == AVMEDIA_TYPE_AUDIO) return !how->mute && p->codec_id != AV_CODEC_ID_NONE;
    if (p->codec_type == AVMEDIA_TYPE_SUBTITLE) return p->codec_id != AV_CODEC_ID_NONE && avformat_query_codec(of, p->codec_id, FF_COMPLIANCE_NORMAL) == 1;
    /* Fonts the subtitles need. */
    return p->codec_type == AVMEDIA_TYPE_ATTACHMENT && how->kind == MKV && p->extradata_size > 0;
}

/* Do these videos fit together, as they are? */
API int hz_match(const HzSrc *a, const HzSrc *b, int mute) {
    int at = 0;
    if (a->kind != b->kind || !fits(a->f->streams[a->video], b->f->streams[b->video])) return 0;
    if (mute) return 1;
    for (int i = 0; i < a->tracks; i++) {
        if (a->f->streams[i]->codecpar->codec_type != AVMEDIA_TYPE_AUDIO) continue;
        while (at < b->tracks && b->f->streams[at]->codecpar->codec_type != AVMEDIA_TYPE_AUDIO) at++;
        if (at >= b->tracks || !fits(a->f->streams[i], b->f->streams[at++])) return 0;
    }
    while (at < b->tracks) if (b->f->streams[at++]->codecpar->codec_type == AVMEDIA_TYPE_AUDIO) return 0;
    return 1;
}

static int turned(AVCodecParameters *p, int by) {
    int32_t by_m[9], m[9] = { 1 << 16, 0, 0, 0, 1 << 16, 0, 0, 0, 1 << 30 }, r[9] = { 0 };
    const int32_t *old = matrix_of(p);
    if (old) memcpy(m, old, sizeof m);
    av_display_rotation_set(by_m, 90.0 * by); /* this one is clockwise, and _get isn't */
    for (int y = 0; y < 2; y++)
        for (int x = 0; x < 2; x++) r[y * 3 + x] = (int32_t)(((int64_t)m[y * 3] * by_m[x] + (int64_t)m[y * 3 + 1] * by_m[3 + x]) >> 16);
    r[8] = 1 << 30;
    /* The turned picture starts at the top left again. */
    int64_t w = p->width, h = p->height;
    for (int x = 0; x < 2; x++) {
        int64_t a = r[x] * w, b = r[3 + x] * h;
        r[6 + x] = (int32_t)-(FFMIN(a, 0) + FFMIN(b, 0));
    }
    av_packet_side_data_remove(p->coded_side_data, &p->nb_coded_side_data, AV_PKT_DATA_DISPLAYMATRIX);
    uint8_t *copy = av_memdup(r, sizeof r);
    if (!copy || !av_packet_side_data_add(&p->coded_side_data, &p->nb_coded_side_data, AV_PKT_DATA_DISPLAYMATRIX, copy, sizeof r, 0)) { av_free(copy); return HZ_MEMORY; }
    return HZ_OK;
}

/* What a new clip keeps of the old one's description. Nothing that could name a part that's gone. */
static void describe(AVDictionary **to, AVDictionary *from, const char *const *keys) {
    for (; *keys; keys++) {
        AVDictionaryEntry *e = av_dict_get(from, *keys, NULL, 0);
        if (e) av_dict_set(to, *keys, e->value, 0);
    }
}

typedef struct {
    AVFormatContext *f;
    AVIOContext *pb;
    Door door;
    int64_t last[MOST_TRACKS]; /* the time of storing, which only goes up */
    int count[MOST_TRACKS];    /* the track's place in the sum, or -1 */
} Out;

static int put_packet(Out *o, HzSum *sum, AVPacket *p, int to, AVRational tb, int64_t base, int64_t off, int64_t at) {
    AVStream *t = o->f->streams[to];
    int64_t add = av_rescale_q(off, US, t->time_base);
    if (p->pts != AV_NOPTS_VALUE) p->pts = av_rescale_q(p->pts - base, tb, t->time_base) + add;
    if (p->dts == AV_NOPTS_VALUE && o->last[to] != AV_NOPTS_VALUE && t->codecpar->codec_type == AVMEDIA_TYPE_VIDEO) p->dts = o->last[to] + 1;
    else p->dts = p->dts == AV_NOPTS_VALUE ? p->pts : av_rescale_q(p->dts - base, tb, t->time_base) + add;
    p->duration = av_rescale_q(p->duration, tb, t->time_base);
    if (o->last[to] != AV_NOPTS_VALUE && p->dts <= o->last[to]) p->dts = o->last[to] + 1;
    if (p->pts != AV_NOPTS_VALUE && p->pts < p->dts) {
        if (t->codecpar->codec_type == AVMEDIA_TYPE_VIDEO) return HZ_BAD;
        p->pts = p->dts;
    }
    o->last[to] = p->dts;
    p->stream_index = to;
    p->pos = -1;
    /* (Sound that begins or ends inside a packet isn't cut any finer.) */
    av_packet_side_data_remove(p->side_data, &p->side_data_elems, AV_PKT_DATA_SKIP_SAMPLES);
    if (o->count[to] >= 0) count(&sum->track[o->count[to]], p, at);
    return av_interleaved_write_frame(o->f, p) < 0 ? (o->pb->error ? HZ_WRITE : HZ_BAD) : HZ_OK;
}

/* One piece, beginning at `*off` in the new video. Adds how long it was. `later`: it isn't the first. */
static int piece(const HzPiece *c, int later, const int *map, Out *o, HzSum *sum, int64_t *off, int is_last, const HzHow *how) {
    HzSrc *s = c->src;
    AVPacket *p = av_packet_alloc();
    int64_t base = AV_NOPTS_VALUE, till = INT64_MIN, heard = INT64_MIN;
    int began = 0, over = 0, early = 0, more = 0, r, whole = c->to >= INT64_MAX / 2;
    if (!p) return HZ_MEMORY;
    only(s, 0);
    for (int i = 0; i < s->tracks; i++) if (map[i] < 0) s->f->streams[i]->discard = AVDISCARD_ALL;
    /* A little before it: the sound of that moment can be stored before the picture. */
    r = go_to(s, FFMAX(0, c->from - 2000000));
    while (r >= 0) {
        int k = av_read_frame(s->f, p);
        if (k == AVERROR_EOF) break;
        if (k < 0) { r = HZ_BAD; break; }
        AVStream *t = s->f->streams[p->stream_index];
        if (late(s, p, how->mute)) { r = HZ_LATE; break; }
        int to = p->stream_index < s->tracks ? map[p->stream_index] : -1;
        if (to < 0) { av_packet_unref(p); continue; }
        /* (A TS file can also say half way that a track is another kind now.) */
        if (t->codecpar->codec_id != o->f->streams[to]->codecpar->codec_id) { r = HZ_KIND; break; }
        if (p->stream_index == s->video) {
            if (p->pts == AV_NOPTS_VALUE) { r = HZ_KIND; break; }
            int64_t at = time_of(s, t, p->pts);
            if (!began) {
                if (p->flags & AV_PKT_FLAG_KEY && !(p->flags & AV_PKT_FLAG_DISCARD) && at == c->from) {
                    began = 1;
                    base = p->pts;
                    if (later && (av_packet_make_writable(p) < 0 || !clean(t, p->data, p->size, 1))) { r = HZ_POINT; break; }
                } else if (at > c->from + 10000000) { r = HZ_POINT; break; }
            }
            if (began && over) {
                /* One of these shown before the end means it can't end there. */
                if (at < c->to && at >= c->from) { r = HZ_POINT; break; }
                over++;
            } else if (began && at >= c->to) {
                over = 1;
            } else if (began && at >= c->from) {
                if (p->flags & AV_PKT_FLAG_DISCARD) { r = HZ_KIND; break; }
                till = FFMAX(till, time_of(s, t, p->pts + FFMAX(p->duration, 0)));
                /* MKV doesn't keep the time of storing, and FFmpeg only knows it after a few pictures. Any
                 * moments just before the first one will do for those. */
                if (p->dts == AV_NOPTS_VALUE && early < 16) p->dts = base - (16 - early++);
                r = put_packet(o, sum, p, to, t->time_base, base, *off, at - c->from + *off);
                if (r >= 0 && how->go && !how->go(how->who, at - c->from + *off)) r = HZ_STOPPED;
            }
            /* The sound may come a little later in the file. */
            if (over > AHEAD && at > c->to + 3000000) { av_packet_unref(p); break; }
        } else if (p->pts != AV_NOPTS_VALUE || p->dts != AV_NOPTS_VALUE) {
            if (p->pts == AV_NOPTS_VALUE) p->pts = p->dts;
            int64_t at = time_of(s, t, p->pts), ends = time_of(s, t, p->pts + FFMAX(p->duration, 0));
            int sound = t->codecpar->codec_type == AVMEDIA_TYPE_AUDIO;
            /* Sound only if all of it is inside. A piece that goes to the end keeps what goes on after the picture. */
            if (at >= c->from && !(p->flags & AV_PKT_FLAG_DISCARD && sound) && (whole ? 1 : sound ? ends <= c->to + 1 : at < c->to)) {
                if (!sound && !whole && ends > c->to) p->duration = av_rescale_q(c->to - at, US, t->time_base);
                if (sound) heard = FFMAX(heard, ends);
                int64_t b = av_rescale_q(c->from + s->start, US, t->time_base);
                r = put_packet(o, sum, p, to, t->time_base, b, *off, at - c->from + *off);
            }
        }
        av_packet_unref(p);
        if (++more > MOST_PACKETS * 16) { r = HZ_BAD; break; }
    }
    av_packet_free(&p);
    only(s, 0);
    if (r < 0) return r;
    if (!began || till == INT64_MIN) return HZ_POINT;
    /* It has to end exactly where it was told to: at the next picture, or where the video ends. */
    if (!whole && !over && till + 1 < c->to) return HZ_POINT;
    /* The next one begins when the sound of this one is over, too. */
    *off += (whole ? is_last ? till : FFMAX(till, heard) : c->to) - c->from;
    return HZ_OK;
}

API int hz_cut(const HzPiece *c, int n, HzIo to, const HzHow *how, HzSum *sum) {
    static const char *const NAMES[] = { "", "mp4", "mov", "matroska", "webm", "mpegts" };
    static const char *const ABOUT[] = { "title", "artist", "album", "date", "comment", "description", "creation_time", "location", "location-eng", "make", "model", NULL };
    static const char *const TRACK[] = { "language", "title", "handler_name", "filename", "mimetype", NULL };
    Out o = { 0 };
    AVDictionary *opts = NULL;
    int map[MOST_TRACKS], r = HZ_KIND, head = 0;
    int64_t off = 0;
    av_log_set_callback(silent);
    memset(sum, 0, sizeof *sum);
    if (n < 1 || how->kind < MP4 || how->kind > TS) return HZ_KIND;
    for (int i = 1; i < n; i++) if (c[i].src != c[0].src && !hz_match(c[0].src, c[i].src, how->mute)) return HZ_MATCH;
    if (how->turn && how->kind == TS) return HZ_TURN;
    const HzSrc *s = c[0].src;
    if (avformat_alloc_output_context2(&o.f, NULL, NAMES[how->kind], NULL) < 0) return HZ_KIND;
    r = HZ_MEMORY;
    if (!(o.pb = door(&o.door, to, 1))) goto done;
    o.f->pb = o.pb;
    o.f->flags |= AVFMT_FLAG_CUSTOM_IO | AVFMT_FLAG_BITEXACT;
    /* Those moments aren't in an MKV, so there's nothing to make room for. */
    if (how->kind == MKV || how->kind == WEBM) o.f->avoid_negative_ts = AVFMT_AVOID_NEG_TS_DISABLED;
    o.f->strict_std_compliance = FF_COMPLIANCE_UNOFFICIAL;
    if (n == 1 || how->kind != TS) describe(&o.f->metadata, s->f->metadata, ABOUT);
    for (int i = 0; i < MOST_TRACKS; i++) map[i] = -1;
    for (int i = 0; i < s->tracks; i++) {
        AVStream *t = s->f->streams[i];
        /* Subtitles and fonts only from one video: others may not have the same ones. */
        int more = t->codecpar->codec_type != AVMEDIA_TYPE_VIDEO && t->codecpar->codec_type != AVMEDIA_TYPE_AUDIO, joined = 0;
        for (int k = 1; k < n; k++) joined |= c[k].src != s;
        if (!wanted(t, s, how, o.f->oformat) || (more && joined)) continue;
        AVStream *a = avformat_new_stream(o.f, NULL);
        if (!a || avcodec_parameters_copy(a->codecpar, t->codecpar) < 0) goto done;
        /* The mark MP4 uses for how it's packed stays when it's MP4 again. */
        if (!(how->kind == MP4 || how->kind == MOV) || !(s->kind == MP4 || s->kind == MOV)) a->codecpar->codec_tag = 0;
        if (t->codecpar->codec_type == AVMEDIA_TYPE_AUDIO) a->codecpar->initial_padding = a->codecpar->trailing_padding = 0;
        a->time_base = t->time_base;
        a->avg_frame_rate = t->avg_frame_rate;
        a->r_frame_rate = t->r_frame_rate;
        a->sample_aspect_ratio = t->sample_aspect_ratio;
        a->disposition = t->disposition;
        describe(&a->metadata, t->metadata, TRACK);
        map[i] = a->index;
        o.last[a->index] = AV_NOPTS_VALUE;
        o.count[a->index] = counts(t) ? sum->tracks++ : -1;
        if (i == s->video && how->turn % 4 && (r = turned(a->codecpar, how->turn % 4)) < 0) goto done;
        r = HZ_MEMORY;
    }
    r = avformat_write_header(o.f, &opts);
    if (r < 0) { r = o.pb->error ? HZ_WRITE : HZ_KIND; goto done; }
    head = 1;
    r = HZ_OK;
    for (int i = 0; i < n && r >= 0; i++) {
        int other[MOST_TRACKS], k = -1;
        const int *m = map;
        if (c[i].src != s) {
            /* The same kinds of track, in the same order (hz_match). */
            const HzSrc *x = c[i].src;
            m = other;
            for (int j = 0; j < MOST_TRACKS; j++) other[j] = -1;
            for (int j = 0; j < x->tracks; j++) {
                if (j == x->video) other[j] = map[s->video];
                else if (x->f->streams[j]->codecpar->codec_type == AVMEDIA_TYPE_AUDIO && !how->mute) {
                    do k++; while (k < s->tracks && s->f->streams[k]->codecpar->codec_type != AVMEDIA_TYPE_AUDIO);
                    if (k < s->tracks) other[j] = map[k];
                }
            }
        }
        r = piece(&c[i], i > 0, m, &o, sum, &off, i == n - 1, how);
    }
done:
    av_dict_free(&opts);
    if (head && r >= 0) {
        int k = av_write_trailer(o.f);
        if (k < 0) r = o.pb->error ? HZ_WRITE : HZ_BAD;
    }
    if (o.pb) {
        avio_flush(o.pb);
        if (r >= 0 && o.pb->error) r = HZ_WRITE;
    }
    avformat_free_context(o.f);
    door_shut(&o.pb);
    return r;
}
