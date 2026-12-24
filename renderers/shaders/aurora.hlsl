cbuffer Inputs : register(b0) {
    float2 resolution;
    float time;
    uint frame;
    float2 mouse;
    uint2 padding;
};
Texture2D night : register(t0);
Texture2D mint : register(t1);
Texture2D blue : register(t2);
Texture2D blush : register(t3);
SamplerState linearClamp : register(s0);

float4 vertex(uint id : SV_VertexID) : SV_Position {
    return float4(id == 2 ? 3 : -1, id == 1 ? 3 : -1, 0, 1);
}

float4 aurora(float4 pos : SV_Position) : SV_Target {
    float2 uv = pos.xy / resolution;
    float2 d = (pos.xy - mouse) / resolution.y;
    float glow = exp2(-10 * dot(d,d));
    float t = time * 0.23;
    float x = uv.x * 5 + t;
    float wave = 0.5 + 0.18*sin(x) + 0.07*sin(2.4*x-t) - 0.07*glow;
    float v = uv.y-wave;
    float3 sky = night.Sample(linearClamp,uv).rgb;
    float3 a = mint.Sample(linearClamp,uv).rgb;
    float3 b = blue.Sample(linearClamp,uv).rgb;
    float3 c = blush.Sample(linearClamp,uv).rgb;
    float3 light = lerp(a,b,smoothstep(0.1,0.7,uv.x));
    light = lerp(light,c,smoothstep(0.65,1,uv.x));
    float folds = 0.72 + 0.18*cos(16*x+v*9) + 0.10*sin(31*x-v*13);
    float curtain = exp2(-abs(v)*(v < 0 ? 7 : 25))*folds;
    float rim = exp2(-90*abs(v)) * (0.25 + 0.05*sin(frame*0.04));
    return float4(sky + light*(curtain + rim) + glow*0.09,1);
}
