cbuffer Params : register(b0)
{
    uint output_count;
    uint raw_width;
    uint raw_height;
    uint active_left;
    uint active_top;
    uint proxy_width;
    uint proxy_height;
    uint cfa_filters;
    uint black0_bits;
    uint black1_bits;
    uint black2_bits;
    uint black3_bits;
    uint white_bits;
    uint cfa_to_rgb_packed;
    uint _pad0;
    uint _pad1;
};

StructuredBuffer<uint> mosaic : register(t0);
RWStructuredBuffer<float4> output_proxy : register(u0);

static const uint DISPATCH_ROW_STRIDE = 65535 * 64;

uint bayer_color_index(uint row, uint col)
{
    return (cfa_filters >> (((((row << 1) & 14) + (col & 1)) << 1))) & 3;
}

float normalize_sensor_sample(uint sample, uint cfa_index)
{
    float black_levels[4] = {
        asfloat(black0_bits),
        asfloat(black1_bits),
        asfloat(black2_bits),
        asfloat(black3_bits)
    };
    float black = black_levels[cfa_index];
    float white = max(asfloat(white_bits), black + 1.0);
    return clamp(((float)sample - black) / (white - black), 0.0, 1.0);
}

uint rgb_channel_for_cfa(uint cfa_index)
{
    return (cfa_to_rgb_packed >> (cfa_index * 8)) & 255;
}

[numthreads(64, 1, 1)]
void main(uint3 dispatch_id : SV_DispatchThreadID)
{
    uint index = dispatch_id.x + dispatch_id.y * DISPATCH_ROW_STRIDE;
    if (index >= output_count || proxy_width == 0 || proxy_height == 0)
    {
        return;
    }

    uint out_x = index % proxy_width;
    uint out_y = index / proxy_width;
    uint src_base_x = active_left + out_x * 2;
    uint src_base_y = active_top + out_y * 2;

    float3 sums = float3(0.0, 0.0, 0.0);
    float3 counts = float3(0.0, 0.0, 0.0);
    float luminance_sum = 0.0;
    float luminance_count = 0.0;

    [unroll]
    for (uint dy = 0; dy < 2; dy++)
    {
        [unroll]
        for (uint dx = 0; dx < 2; dx++)
        {
            uint src_x = src_base_x + dx;
            uint src_y = src_base_y + dy;
            if (src_x >= raw_width || src_y >= raw_height)
            {
                continue;
            }

            uint raw_index = src_y * raw_width + src_x;
            uint cfa_index = bayer_color_index(src_y, src_x);
            float normalized = normalize_sensor_sample(mosaic[raw_index], cfa_index);
            luminance_sum += normalized;
            luminance_count += 1.0;

            uint channel = rgb_channel_for_cfa(cfa_index);
            if (channel == 0)
            {
                sums.x += normalized;
                counts.x += 1.0;
            }
            else if (channel == 1)
            {
                sums.y += normalized;
                counts.y += 1.0;
            }
            else if (channel == 2)
            {
                sums.z += normalized;
                counts.z += 1.0;
            }
        }
    }

    float fallback = luminance_count > 0.0 ? luminance_sum / luminance_count : 0.0;
    float3 rgb = float3(
        counts.x > 0.0 ? sums.x / counts.x : fallback,
        counts.y > 0.0 ? sums.y / counts.y : fallback,
        counts.z > 0.0 ? sums.z / counts.z : fallback
    );
    output_proxy[index] = float4(rgb, 1.0);
}
