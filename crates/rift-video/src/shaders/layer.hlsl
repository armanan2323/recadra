// Draws one source onto the canvas with a selectable resampling filter.
//
// p[0]  matrix a, b, c, d (unit square to canvas pixels)
// p[1]  translation x, y; canvas width, height
// p[2]  visible part of the source in pixels: left, top, right, bottom.
//       Swapped edges mirror the picture.
// p[3]  source width, height; opacity; 1 when the source is opaque
#include "common.hlsli"

struct Layer
{
    float4 position : SV_Position;
    float2 pixel : TEXCOORD0;
};

Layer vs_layer(uint id : SV_VertexID)
{
    float2 u = float2(id & 1, id >> 1);
    float2 c = float2(p[0].x * u.x + p[0].z * u.y, p[0].y * u.x + p[0].w * u.y) + p[1].xy;
    Layer o;
    o.position = float4(c / p[1].zw * float2(2, -2) + float2(-1, 1), 0, 1);
    o.pixel = lerp(p[2].xy, p[2].zw, u);
    return o;
}

// Centres of the outermost visible pixels. Sampling never leaves this range, so
// cropped pixels do not bleed into the edge.
static const float2 first_pixel = min(p[2].xy, p[2].zw) + 0.5;
static const float2 last_pixel = max(max(p[2].xy, p[2].zw) - 0.5, first_pixel);

float4 finish(float4 color)
{
    if (p[3].w > 0.5)
        color.a = 1;
    return color * p[3].z;
}

float4 fetch(int2 pixel)
{
    int2 inside = clamp(pixel, int2(first_pixel), int2(last_pixel));
    return tex0.Load(int3(inside, 0));
}

// Filters with negative weights can overshoot.
float4 limit(float4 color)
{
    if (p[3].w > 0.5)
        color.a = 1;
    color.a = saturate(color.a);
    color.rgb = clamp(color.rgb, 0, color.a);
    return color;
}

// Used for "point" and "bilinear". The caller binds the matching sampler to s0.
float4 ps_sampled(Layer i) : SV_Target
{
    float2 at = clamp(i.pixel, first_pixel, last_pixel);
    return finish(tex0.Sample(point_clamp, at / p[3].xy));
}

float4 cubic(float f)
{
    // Catmull-Rom weights for the pixels at -1, 0, 1 and 2.
    return float4(
        f * (-0.5 + f * (1.0 - 0.5 * f)),
        1.0 + f * f * (-2.5 + 1.5 * f),
        f * (0.5 + f * (2.0 - 1.5 * f)),
        f * f * (-0.5 + 0.5 * f));
}

float4 ps_bicubic(Layer i) : SV_Target
{
    float2 at = i.pixel - 0.5;
    int2 base = int2(floor(at));
    float2 f = at - base;
    float4 wx = cubic(f.x), wy = cubic(f.y);
    float4 sum = 0;
    [unroll] for (int y = 0; y < 4; y++)
        [unroll] for (int x = 0; x < 4; x++)
            sum += fetch(base + int2(x - 1, y - 1)) * (wx[x] * wy[y]);
    return finish(limit(sum));
}

float lanczos3(float x)
{
    const float pi = 3.14159265;
    x = abs(x);
    if (x < 1e-4)
        return 1;
    if (x >= 3)
        return 0;
    return 3 * sin(pi * x) * sin(pi * x / 3) / (pi * pi * x * x);
}

float4 ps_lanczos(Layer i) : SV_Target
{
    float2 at = i.pixel - 0.5;
    int2 base = int2(floor(at));
    float2 f = at - base;
    float4 sum = 0;
    float total = 0;
    [unroll] for (int y = -2; y <= 3; y++)
    {
        float wy = lanczos3(f.y - y);
        [unroll] for (int x = -2; x <= 3; x++)
        {
            float w = lanczos3(f.x - x) * wy;
            sum += fetch(base + int2(x, y)) * w;
            total += w;
        }
    }
    return finish(limit(sum / total));
}

// Averages every source pixel that an output pixel covers.
float4 ps_area(Layer i) : SV_Target
{
    float2 reach = max(0.5 * (abs(ddx(i.pixel)) + abs(ddy(i.pixel))), 0.5);
    float2 from = clamp(i.pixel - reach, first_pixel - 0.5, last_pixel + 0.5);
    float2 to = clamp(i.pixel + reach, first_pixel - 0.5, last_pixel + 0.5);
    int2 start = int2(floor(from));
    // At most 16 samples per axis. Extreme reductions skip pixels evenly.
    int2 stride = max((int2(ceil(to)) - start + 15) >> 4, 1);
    float4 sum = 0;
    float total = 0;
    [loop] for (int y = start.y; y < to.y; y += stride.y)
    {
        float hy = min(to.y, y + stride.y) - max(from.y, y);
        [loop] for (int x = start.x; x < to.x; x += stride.x)
        {
            float w = (min(to.x, x + stride.x) - max(from.x, x)) * hy;
            sum += fetch(int2(x, y) + (stride >> 1)) * w;
            total += w;
        }
    }
    return finish(limit(total > 0 ? sum / total : fetch(int2(i.pixel))));
}
