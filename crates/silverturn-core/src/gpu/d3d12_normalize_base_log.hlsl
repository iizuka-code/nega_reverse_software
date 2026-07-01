StructuredBuffer<float4> input_rgb : register(t0);
RWStructuredBuffer<float4> output_d : register(u0);

static const uint DISPATCH_ROW_STRIDE = 65535 * 64;

cbuffer Params : register(b0)
{
    uint count;
    float black_r;
    float black_g;
    float black_b;
    float base_r;
    float base_g;
    float base_b;
    float gain_r;
    float gain_g;
    float gain_b;
    float chroma_density_gain;
    float epsilon;
};

static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);
static const float INV_LN_10 = 0.4342944819032518;

[numthreads(64, 1, 1)]
void main(uint3 tid : SV_DispatchThreadID)
{
    uint idx = tid.x + tid.y * DISPATCH_ROW_STRIDE;
    if (idx >= count)
    {
        return;
    }

    float3 rgb = input_rgb[idx].rgb;
    float3 black = float3(black_r, black_g, black_b);
    float3 base = float3(base_r, base_g, base_b);
    float3 gains = float3(gain_r, gain_g, gain_b);
    float3 signal = rgb - black;

    float3 d = float3(0.0, 0.0, 0.0);

    [unroll]
    for (uint channel = 0; channel < 3; channel++)
    {
        float value = signal[channel];
        float base_value = base[channel];
        if (isfinite(value) && isfinite(base_value) && value > epsilon && base_value > epsilon)
        {
            float t = value / base_value;
            d[channel] = -log(max(t, epsilon)) * INV_LN_10 * gains[channel];
        }
        else
        {
            d[channel] = asfloat(0x7fc00000);
        }
    }

    float chroma_gain = clamp(chroma_density_gain, 0.5, 2.0);
    if (abs(chroma_gain - 1.0) > 1.0e-7)
    {
        float y = dot(d, LUMA);
        d = y.xxx + chroma_gain * (d - y.xxx);
    }

    output_d[idx] = float4(d, 1.0);
}
