cbuffer Frame : register(b0) {
    float2 size;        // window, in pixels
    float  time;
    int    mode;        // 0 aurora, 1 spectrum, 2 video, 3 black
    float  brightness;
    float  seed;        // 0..1
    float2 cover;       // how much of the video is visible on each axis when it fills the window
    float4 textRect;    // x, y, w, h in pixels
    float4 textColor;   // a = opacity
    float  pill;        // opacity of the dark rounded box behind the text
    float3 unused;
};
Texture2D<float>  textTexture  : register(t0);
Texture2D<float4> videoTexture : register(t1);
SamplerState      smooth       : register(s0);

float4 vs(uint id : SV_VertexID) : SV_Position {
    float2 p = float2((id << 1) & 2, id & 2);
    return float4(p * float2(2, -2) + float2(-1, 1), 0, 1);
}

float3 hsv(float h, float s, float v) {
    float3 k = saturate(abs(frac(h + float3(0, 2.0 / 3, 1.0 / 3)) * 6 - 3) - 1);
    return v * lerp(1, k, s);
}

// Large soft fields of colour drifting over a shifting background.
float3 aurora(float2 px) {
    float3 c = hsv(seed + time * 3 / 360, 0.65, 0.16);
    float big = max(size.x, size.y);
    for (int i = 0; i < 6; i++) {
        float a = frac(sin((i + 1) * 12.9898 + seed * 78.233) * 43758.5453);
        float b = frac(sin((i + 1) * 39.3468 + seed * 11.135) * 24634.6345);
        float phase = a * 6.2832, speed = 0.05 + b * 0.08;
        float radius = big * (0.325 + 0.125 * sin(time * speed * 1.7 + phase));
        float2 centre = size * 0.5 + size * 0.5 * float2(cos(time * speed + phase), sin(time * speed * 1.3 + phase * 2));
        float k = saturate(1 - length(px - centre) / radius);
        c = lerp(c, hsv(seed + i / 6.0 + time * 9 / 360, 0.85, 1), 0.745 * k * k * (3 - 2 * k));
    }
    return c;
}

// A rotating rainbow that takes every pixel through every hue.
float3 spectrum(float2 uv) {
    float a = time * 0.2;
    float s = dot(uv - 0.5, float2(cos(a), sin(a))) + 0.5;
    return hsv(time * 25 / 360 + s * 300 / 360, 1, 1);
}

float3 video(float2 uv) {
    float2 drift = float2(sin(time * 0.05), cos(time * 0.037)) * 0.012;
    return videoTexture.Sample(smooth, 0.5 + (uv - 0.5) * cover / 1.03 + drift * cover).rgb;
}

float4 ps(float4 pos : SV_Position) : SV_Target {
    float2 px = pos.xy, uv = px / size;
    float3 c = mode == 0 ? aurora(px) : mode == 1 ? spectrum(uv) : mode == 2 ? video(uv) : 0;
    c *= brightness;
    if (mode < 2) // a touch of noise hides banding in the dark gradients
        c += (frac(sin(dot(px + frac(time) * 61, float2(12.9898, 78.233))) * 43758.5453) - 0.5) / 255;

    float2 t = px - textRect.xy;
    if (pill > 0) {
        float2 pad = float2(20, 11), half = textRect.zw * 0.5 + pad;
        float r = 14 * textRect.w / 20;
        float2 q = abs(t - textRect.zw * 0.5) - half + r;
        c = lerp(c, float3(0.04, 0.047, 0.07), pill * saturate(0.5 - (length(max(q, 0)) + min(max(q.x, q.y), 0) - r)));
    }
    if (all(t >= 0) && all(t < textRect.zw))
        c = lerp(c, textColor.rgb, textColor.a * textTexture.Sample(smooth, t / textRect.zw));
    return float4(c, 1);
}
