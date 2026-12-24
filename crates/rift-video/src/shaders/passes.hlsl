// Passes that cover the whole render target.
#include "common.hlsli"

struct Full
{
    float4 position : SV_Position;
    float2 uv : TEXCOORD0;
};

// One triangle that covers the target.
Full vs_full(uint id : SV_VertexID)
{
    Full o;
    o.uv = float2((id << 1) & 2, id & 2);
    o.position = float4(o.uv * float2(2, -2) + float2(-1, 1), 0, 1);
    return o;
}

// ---- Input conversion. p[0..2] rows of the YUV to RGB matrix, offset in w.

float3 to_rgb(float3 yuv)
{
    float4 v = float4(yuv, 1);
    return saturate(float3(dot(p[0], v), dot(p[1], v), dot(p[2], v)));
}

float4 ps_nv12(Full i) : SV_Target
{
    float y = tex0.Load(int3(i.position.xy, 0)).r;
    return float4(to_rgb(float3(y, tex1.Sample(linear_clamp, i.uv).rg)), 1);
}

// tex0 holds two pixels per texel as Y0 U Y1 V.
float4 ps_yuy2(Full i) : SV_Target
{
    int2 at = int2(i.position.xy);
    float4 pair = tex0.Load(int3(at.x >> 1, at.y, 0));
    float2 chroma = pair.ga;
    if (at.x & 1)
    {
        uint w, h;
        tex0.GetDimensions(w, h);
        int next = min((at.x >> 1) + 1, int(w) - 1);
        chroma = (chroma + tex0.Load(int3(next, at.y, 0)).ga) * 0.5;
    }
    return float4(to_rgb(float3((at.x & 1) ? pair.b : pair.r, chroma)), 1);
}

float4 ps_premultiply(Full i) : SV_Target
{
    float4 c = tex0.Load(int3(i.position.xy, 0));
    return float4(c.rgb * c.a, c.a);
}

// ---- Filters. They receive and return premultiplied colors.
// p[7].x is 1 when the input is opaque and its alpha must be ignored.

float4 input(int2 at)
{
    float4 c = tex0.Load(int3(at, 0));
    if (p[7].x > 0.5)
        c.a = 1;
    return c;
}

float4 straight(float4 c)
{
    return c.a > 0 ? float4(c.rgb / c.a, c.a) : 0;
}

// p[0..2] rows of the color matrix, offset in w. p[3] gamma exponent, opacity.
float4 ps_color_correction(Full i) : SV_Target
{
    float4 c = straight(input(int2(i.position.xy)));
    float4 v = float4(pow(max(c.rgb, 0), p[3].x), 1);
    c.rgb = saturate(float3(dot(p[0], v), dot(p[1], v), dot(p[2], v)));
    c.a *= p[3].y;
    return float4(c.rgb * c.a, c.a);
}

float2 chroma_of(float3 rgb)
{
    float y = dot(rgb, float3(0.2126, 0.7152, 0.0722));
    return float2((rgb.b - y) / 1.8556, (rgb.r - y) / 1.5748);
}

// p[0] key Cb, Cr, similarity, smoothness. p[1] spill reduction.
float4 ps_chroma_key(Full i) : SV_Target
{
    int2 at = int2(i.position.xy);
    float4 c = straight(input(at));
    uint w, h;
    tex0.GetDimensions(w, h);
    int2 last = int2(w, h) - 1;
    // Cameras store color at half resolution. Averaging the neighbours avoids
    // blocky edges.
    float2 chroma = chroma_of(c.rgb) * 2;
    chroma += chroma_of(straight(input(clamp(at + int2(1, 0), 0, last))).rgb);
    chroma += chroma_of(straight(input(clamp(at - int2(1, 0), 0, last))).rgb);
    chroma += chroma_of(straight(input(clamp(at + int2(0, 1), 0, last))).rgb);
    chroma += chroma_of(straight(input(clamp(at - int2(0, 1), 0, last))).rgb);
    float beyond = distance(chroma / 6, p[0].xy) - p[0].z;
    float mask = pow(saturate(beyond / max(p[0].w, 1e-3)), 1.5);
    float keep = p[1].x > 0 ? pow(saturate(beyond / p[1].x), 1.5) : 1;
    float grey = dot(c.rgb, float3(0.2126, 0.7152, 0.0722));
    c.rgb = lerp(grey.xxx, c.rgb, keep);
    c.a *= mask;
    return float4(c.rgb * c.a, c.a);
}

// p[0] amount
float4 ps_sharpen(Full i) : SV_Target
{
    int2 at = int2(i.position.xy);
    uint w, h;
    tex0.GetDimensions(w, h);
    int2 last = int2(w, h) - 1;
    float4 c = input(at);
    float3 around = input(clamp(at + int2(1, 0), 0, last)).rgb
        + input(clamp(at - int2(1, 0), 0, last)).rgb
        + input(clamp(at + int2(0, 1), 0, last)).rgb
        + input(clamp(at - int2(0, 1), 0, last)).rgb;
    c.rgb = clamp(c.rgb + p[0].x * (4 * c.rgb - around), 0, c.a);
    return c;
}

// ---- Transitions from tex0 to tex1.
// p[0] progress 0..1, kind (0 fade, 1 fade to color, 2 slide, 3 wipe), direction
//      (-1 moves left, 1 moves right). p[1] color.
float4 ps_transition(Full i) : SV_Target
{
    float t = p[0].x;
    int kind = int(p[0].y);
    float dir = p[0].z;
    if (kind == 0)
    {
        return lerp(tex0.Sample(point_clamp, i.uv), tex1.Sample(point_clamp, i.uv), t);
    }
    if (kind == 1)
    {
        return t < 0.5
            ? lerp(tex0.Sample(point_clamp, i.uv), p[1], t * 2)
            : lerp(p[1], tex1.Sample(point_clamp, i.uv), t * 2 - 1);
    }
    if (kind == 2)
    {
        float x = i.uv.x - dir * t;
        bool old = x >= 0 && x < 1;
        return old
            ? tex0.SampleLevel(point_clamp, float2(x, i.uv.y), 0)
            : tex1.SampleLevel(point_clamp, float2(x + dir, i.uv.y), 0);
    }
    // The edge is softened over two percent of the width.
    float along = dir < 0 ? 1 - i.uv.x : i.uv.x;
    float shown = saturate((t * 1.02 - along) / 0.02);
    return lerp(tex0.Sample(point_clamp, i.uv), tex1.Sample(point_clamp, i.uv), shown);
}

// ---- Output conversion. p[0..2] rows of the RGB to YUV matrix, offset in w.

float ps_luma(Full i) : SV_Target
{
    return dot(p[0], float4(tex0.Load(int3(i.position.xy, 0)).rgb, 1));
}

// Chroma sits on the left column, between two rows, as H.264 expects by default.
// p[3] source width, height
float2 ps_chroma(Full i) : SV_Target
{
    float2 at = floor(i.position.xy) * 2 + float2(0.5, 1);
    float3 c = tex0.Sample(linear_clamp, at / p[3].xy).rgb * 0.5;
    c += tex0.Sample(linear_clamp, (at - float2(1, 0)) / p[3].xy).rgb * 0.25;
    c += tex0.Sample(linear_clamp, (at + float2(1, 0)) / p[3].xy).rgb * 0.25;
    return float2(dot(p[1], float4(c, 1)), dot(p[2], float4(c, 1)));
}
