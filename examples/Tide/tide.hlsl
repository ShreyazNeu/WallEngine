cbuffer Inputs : register(b0) {
    float2 resolution;
    float time;
    uint frame;
    float2 mouse;
    uint2 padding;
};
#include "palette.hlsli"

float4 main(float4 position : SV_Position) : SV_Target {
    float2 uv = position.xy / resolution;
    float2 p = (position.xy - resolution * 0.5) / resolution.y;
    float t = time * 0.23;
    float a = sin(p.x * 2.9 + t) * 0.16 + sin(p.x * 5.1 - t) * 0.055;
    float d = p.y - a;
    float shimmer = 0.5 + 0.5 * cos(18 * d + 2 * sin(t + p.x * 3));
    float crest = exp2(-abs(d) * 15) * (0.55 + shimmer * 0.45);
    float3 sea = lerp(deep, shelf, saturate(uv.y * 0.65 + a));
    float3 color = sea + crest * foam + exp2(-abs(d + 0.12) * 8) * dusk;
    return float4(color * (1.0 - 0.32 * dot(p, p)), 1);
}
