cbuffer Params : register(b0)
{
    uint pixel_count;
    float base_r;
    float base_g;
    float base_b;
    float black_r;
    float black_g;
    float black_b;
    float white_r;
    float white_g;
    float white_b;
    float gain_r;
    float gain_g;
    float gain_b;
    float soft_shoulder;
    float epsilon;
    uint _pad0;
};

StructuredBuffer<float4> input_rgb : register(t0);
RWStructuredBuffer<float4> output_linear : register(u0);
RWStructuredBuffer<float4> output_preview : register(u1);

static const uint DISPATCH_ROW_STRIDE = 65535 * 64;

static const float INV_LN_10 = 0.4342944819032518;

float safe01(float value)
{
    return isfinite(value) ? clamp(value, 0.0, 1.0) : 0.0;
}

float soft_limit(float value, float strength)
{
    if (strength <= 0.0)
    {
        return value;
    }
    if (value < 0.0)
    {
        return value / (1.0 + strength * abs(value) * 4.0);
    }
    if (value > 1.0)
    {
        float excess = value - 1.0;
        return 1.0 + excess / (1.0 + strength * excess * 4.0);
    }
    return value;
}

float neutral_tone(float value, float shoulder)
{
    float x = clamp(value, 0.0, 1.0);
    float smooth = x * x * (3.0 - 2.0 * x);
    float y = x * 0.72 + smooth * 0.28;
    if (shoulder > 0.0 && y > 0.78)
    {
        float knee = 0.78;
        float compressed = knee + (1.0 - knee) * (1.0 - exp(-(y - knee) / (1.0 - knee)));
        y = y * (1.0 - shoulder) + compressed * shoulder;
    }
    return clamp(y, 0.0, 1.0);
}

float smoothstep01(float edge0, float edge1, float value)
{
    float t = clamp((value - edge0) / max(edge1 - edge0, 1.0e-6), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

float3 neutralize_highlight_white(float3 rgb)
{
    float lum = clamp(dot(rgb, float3(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
    if (lum <= 0.78)
    {
        return rgb;
    }
    float max_channel = max(rgb.r, max(rgb.g, rgb.b));
    float min_channel = min(rgb.r, min(rgb.g, rgb.b));
    float chroma = max(max_channel - min_channel, 0.0);
    if (chroma >= 0.42)
    {
        return rgb;
    }
    float highlight_weight = smoothstep01(0.78, 0.96, lum);
    float white_likeness = 1.0 - smoothstep01(0.16, 0.42, chroma);
    float amount = clamp(highlight_weight * white_likeness * 0.9, 0.0, 0.9);
    return clamp(lerp(rgb, float3(lum, lum, lum), amount), 0.0, 1.0);
}

[numthreads(64, 1, 1)]
void main(uint3 dispatch_id : SV_DispatchThreadID)
{
    uint index = dispatch_id.x + dispatch_id.y * DISPATCH_ROW_STRIDE;
    if (index >= pixel_count)
    {
        return;
    }

    float3 base = max(float3(base_r, base_g, base_b), float3(epsilon, epsilon, epsilon));
    float3 black = float3(black_r, black_g, black_b);
    float3 white = float3(white_r, white_g, white_b);
    float3 gains = float3(gain_r, gain_g, gain_b);
    float3 rgb = input_rgb[index].rgb;
    float3 out_rgb = float3(0.0, 0.0, 0.0);

    [unroll]
    for (uint channel = 0; channel < 3; channel++)
    {
        float transmission = clamp(safe01(rgb[channel]) / base[channel], epsilon, 1.0);
        float density = -log(max(transmission, epsilon)) * INV_LN_10;
        float width = max(white[channel] - black[channel], 1.0e-4);
        float scaled = soft_limit((density - black[channel]) / width, soft_shoulder);
        float neutral = clamp(scaled, 0.0, 1.0) * gains[channel];
        out_rgb[channel] = neutral_tone(clamp(neutral, 0.0, 1.0), soft_shoulder);
    }
    out_rgb = neutralize_highlight_white(out_rgb);

    output_linear[index] = float4(out_rgb, 1.0);
    output_preview[index] = float4(out_rgb, 1.0);
}
