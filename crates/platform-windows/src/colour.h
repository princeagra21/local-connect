#pragma once
#include <algorithm>
#include <cstdint>
#include <emmintrin.h>

// BT.601 limited range, with the same integer rounding for vector and tail
// pixels. x64 always has SSE2. Unaligned loads support padded MFT surfaces.
namespace colour
{
using V = __m128i;
using Byte = std::uint8_t;
inline Byte clip(int x)
{
    return Byte(std::clamp(x, 0, 255));
}
inline V mul(V v, short k)
{
    return _mm_mullo_epi16(v, _mm_set1_epi16(k));
}
// Convert a pair of four-pixel BGRA blocks to eight 16-bit channel values.
template <int shift> inline V channel(V a, V b)
{
    V mask = _mm_set1_epi32(255);
    return _mm_packs_epi32(_mm_and_si128(_mm_srli_epi32(a, shift), mask),
                           _mm_and_si128(_mm_srli_epi32(b, shift), mask));
}
inline void luma(const Byte *p, Byte *out, V &b, V &g, V &r)
{
    V first = _mm_loadu_si128(reinterpret_cast<const V *>(p));
    V last = _mm_loadu_si128(reinterpret_cast<const V *>(p + 16));
    b = channel<0>(first, last);
    g = channel<8>(first, last);
    r = channel<16>(first, last);
    V sum = _mm_add_epi16(_mm_add_epi16(mul(r, 66), mul(g, 129)), mul(b, 25));
    V y = _mm_srli_epi16(_mm_add_epi16(sum, _mm_set1_epi16(128 + 16 * 256)), 8);
    _mm_storel_epi64(reinterpret_cast<V *>(out), _mm_packus_epi16(y, y));
}
inline V chroma(V b, V g, V r, short kb, short kg, short kr)
{
    // Sum horizontal pairs after adding the two rows. Intermediates need 32 bits.
    V sum = _mm_add_epi32(_mm_madd_epi16(b, _mm_set1_epi16(kb)), _mm_madd_epi16(g, _mm_set1_epi16(kg)));
    sum = _mm_add_epi32(sum, _mm_madd_epi16(r, _mm_set1_epi16(kr)));
    return _mm_srai_epi32(_mm_add_epi32(sum, _mm_set1_epi32(512 + 128 * 1024)), 10);
}
inline void toNv12(const Byte *src, Byte *dst, int w, int h)
{
    Byte *uv = dst + w * h;
    for (int y = 0; y < h; y += 2)
    {
        int x = 0;
        for (; x + 8 <= w; x += 8)
        {
            V b, g, r, b1, g1, r1;
            int k = y * w + x;
            luma(src + k * 4, dst + k, b, g, r);
            luma(src + (k + w) * 4, dst + k + w, b1, g1, r1);
            b = _mm_add_epi16(b, b1);
            g = _mm_add_epi16(g, g1);
            r = _mm_add_epi16(r, r1);
            V u = chroma(b, g, r, 112, -74, -38);
            V v = chroma(b, g, r, -18, -94, 112);
            V pairs = _mm_packs_epi32(_mm_unpacklo_epi32(u, v), _mm_unpackhi_epi32(u, v));
            _mm_storel_epi64(reinterpret_cast<V *>(uv), _mm_packus_epi16(pairs, pairs));
            uv += 8;
        }
        for (; x < w; x += 2)
        {
            int r = 0, g = 0, b = 0;
            for (int j = 0; j < 2; j++)
                for (int i = 0; i < 2; i++)
                {
                    int k = (y + j) * w + x + i;
                    auto px = src + 4 * k;
                    dst[k] = Byte(((66 * px[2] + 129 * px[1] + 25 * px[0] + 128) >> 8) + 16);
                    b += px[0];
                    g += px[1];
                    r += px[2];
                }
            *uv++ = clip(((-38 * r - 74 * g + 112 * b + 512) >> 10) + 128);
            *uv++ = clip(((112 * r - 94 * g - 18 * b + 512) >> 10) + 128);
        }
    }
}
inline V component(V y0, V y1, V uv, short ku, short kv)
{
    V pairs = _mm_madd_epi16(uv, _mm_set_epi16(kv, ku, kv, ku, kv, ku, kv, ku));
    V lo = _mm_add_epi32(y0, _mm_unpacklo_epi32(pairs, pairs));
    V hi = _mm_add_epi32(y1, _mm_unpackhi_epi32(pairs, pairs));
    V values = _mm_packs_epi32(_mm_srai_epi32(lo, 8), _mm_srai_epi32(hi, 8));
    return _mm_packus_epi16(values, values);
}
inline void fromNv12(const Byte *src, Byte *dst, int width, int height, int stride, int rows)
{
    auto start = src + stride * rows;
    const V zero = _mm_setzero_si128(), one = _mm_set1_epi16(1);
    const V factor = _mm_set_epi16(128, 298, 128, 298, 128, 298, 128, 298);
    for (int y = 0; y < height; y++)
    {
        const Byte *uv = start + (y / 2) * stride;
        int x = 0;
        for (; x + 8 <= width; x += 8)
        {
            V ys = _mm_loadl_epi64(reinterpret_cast<const V *>(src + y * stride + x));
            V pairs = _mm_loadl_epi64(reinterpret_cast<const V *>(uv + x));
            ys = _mm_sub_epi16(_mm_unpacklo_epi8(ys, zero), _mm_set1_epi16(16));
            pairs = _mm_sub_epi16(_mm_unpacklo_epi8(pairs, zero), _mm_set1_epi16(128));
            V lo = _mm_madd_epi16(_mm_unpacklo_epi16(ys, one), factor);
            V hi = _mm_madd_epi16(_mm_unpackhi_epi16(ys, one), factor);
            V bg = _mm_unpacklo_epi8(component(lo, hi, pairs, 516, 0), component(lo, hi, pairs, -100, -208));
            V ra = _mm_unpacklo_epi8(component(lo, hi, pairs, 0, 409), _mm_set1_epi8(-1));
            _mm_storeu_si128(reinterpret_cast<V *>(dst), _mm_unpacklo_epi16(bg, ra));
            _mm_storeu_si128(reinterpret_cast<V *>(dst + 16), _mm_unpackhi_epi16(bg, ra));
            dst += 32;
        }
        for (; x < width; x++)
        {
            int c = 298 * (src[y * stride + x] - 16) + 128;
            int d = uv[x & ~1] - 128, e = uv[(x & ~1) + 1] - 128;
            *dst++ = clip((c + 516 * d) >> 8);
            *dst++ = clip((c - 100 * d - 208 * e) >> 8);
            *dst++ = clip((c + 409 * e) >> 8);
            *dst++ = 255;
        }
    }
}
} // namespace colour
