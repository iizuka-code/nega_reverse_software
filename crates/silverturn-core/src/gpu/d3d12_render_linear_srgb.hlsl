cbuffer Params : register(b0)
{
    uint pixel_count;
    uint tone_curve_mode;
    uint gamut_mode;
    uint render_contrast_bits;
    uint render_saturation_bits;
    uint epsilon_bits;
    uint _pad0;
    uint _pad1;
};

StructuredBuffer<float4> input_pixels : register(t0);
RWStructuredBuffer<float4> output_linear : register(u0);
RWStructuredBuffer<float4> output_srgb : register(u1);

static const uint DISPATCH_ROW_STRIDE = 65535 * 64;

static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);

float safe_value(float value)
{
    return isfinite(value) ? value : 0.0;
}

float luma(float3 rgb)
{
    return dot(rgb, LUMA);
}

float tone_curve(float y, float contrast, float epsilon)
{
    y = clamp(y, 0.0, 1.0);
    if (tone_curve_mode == 1)
    {
        return clamp(0.5 + contrast * (y - 0.5), 0.0, 1.0);
    }
    if (tone_curve_mode == 2)
    {
        float y_safe = clamp(y, epsilon, 1.0 - epsilon);
        return 1.0 / (1.0 + pow((1.0 - y_safe) / y_safe, contrast));
    }
    return y;
}

float3 gamut_map(float3 rgb)
{
    if (gamut_mode == 0)
    {
        return clamp(rgb, 0.0, 1.0);
    }

    if (all(rgb >= 0.0) && all(rgb <= 1.0))
    {
        return rgb;
    }

    float y = clamp(luma(rgb), 0.0, 1.0);
    float3 chroma = rgb - y.xxx;
    float amount = 1.0;

    [unroll]
    for (uint channel = 0; channel < 3; channel++)
    {
        float delta = chroma[channel];
        if (delta > 1.0e-6)
        {
            amount = min(amount, (1.0 - y) / delta);
        }
        else if (delta < -1.0e-6)
        {
            amount = min(amount, -y / delta);
        }
    }

    amount = clamp(amount, 0.0, 1.0);
    return clamp(y.xxx + amount * chroma, 0.0, 1.0);
}

float srgb_encode(float x)
{
    x = clamp(x, 0.0, 1.0);
    if (x <= 0.0031308)
    {
        return 12.92 * x;
    }
    return 1.055 * pow(x, 1.0 / 2.4) - 0.055;
}

[numthreads(64, 1, 1)]
void main(uint3 dispatch_id : SV_DispatchThreadID)
{
    uint index = dispatch_id.x + dispatch_id.y * DISPATCH_ROW_STRIDE;
    if (index >= pixel_count)
    {
        return;
    }

    float contrast = asfloat(render_contrast_bits);
    float saturation = clamp(asfloat(render_saturation_bits), 0.0, 4.0);
    float epsilon = max(asfloat(epsilon_bits), 1.0e-7);

    float4 src = input_pixels[index];
    float3 linear_rgb = float3(safe_value(src.x), safe_value(src.y), safe_value(src.z));

    float y = luma(linear_rgb);
    float y_tone = tone_curve(y, contrast, epsilon);
    float scale = y > epsilon ? y_tone / y : 0.0;
    float3 toned = linear_rgb * scale;

    float y_sat = luma(toned);
    float3 saturated = y_sat.xxx + saturation * (toned - y_sat.xxx);
    float3 mapped = gamut_map(saturated);

    float3 srgb = float3(
        srgb_encode(mapped.x),
        srgb_encode(mapped.y),
        srgb_encode(mapped.z)
    );
    output_linear[index] = float4(mapped, 1.0);
    output_srgb[index] = float4(srgb, 1.0);
}
