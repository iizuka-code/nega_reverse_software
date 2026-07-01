cbuffer Params : register(b0)
{
    uint pixel_count;
    uint input_color_space;
    uint _pad1;
    uint _pad2;
    uint _pad3;
    uint _pad4;
    uint _pad5;
    uint _pad6;
};

StructuredBuffer<float4> input_pixels : register(t0);
RWStructuredBuffer<float4> output_srgb : register(u0);

static const uint DISPATCH_ROW_STRIDE = 65535 * 64;

static const float3x3 REC2020_TO_LINEAR_SRGB = float3x3(
    1.660491, -0.5876411, -0.07284987,
    -0.12455047, 1.1328999, -0.008349423,
    -0.018150762, -0.1005789, 1.1187297
);

float safe_value(float value)
{
    return isfinite(value) ? value : 0.0;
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

    float4 src = input_pixels[index];
    float3 rgb = float3(safe_value(src.x), safe_value(src.y), safe_value(src.z));
    if (input_color_space == 1)
    {
        rgb = mul(REC2020_TO_LINEAR_SRGB, rgb);
    }
    output_srgb[index] = float4(
        srgb_encode(rgb.x),
        srgb_encode(rgb.y),
        srgb_encode(rgb.z),
        1.0
    );
}
