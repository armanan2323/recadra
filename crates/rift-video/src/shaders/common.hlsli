// Bindings shared by all shaders. Each pass documents how it uses `p`.
cbuffer Params : register(b0)
{
    float4 p[8];
};

Texture2D<float4> tex0 : register(t0);
Texture2D<float4> tex1 : register(t1);
SamplerState point_clamp : register(s0);
SamplerState linear_clamp : register(s1);
