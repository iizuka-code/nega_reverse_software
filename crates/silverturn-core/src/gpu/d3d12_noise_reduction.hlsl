cbuffer Params : register(b0)
{
    uint pixel_count;
    uint image_width;
    uint image_height;
    uint denoise_radius;
    uint luma_strength_bits;
    uint chroma_strength_bits;
    uint spatial_sigma_bits;
    uint range_sigma_bits;
    uint edge_protection_bits;
    uint epsilon_bits;
    uint _pad0;
    uint _pad1;
};

StructuredBuffer<float4> input_pixels : register(t0);
RWStructuredBuffer<float4> output_pixels : register(u0);

static const uint DISPATCH_ROW_STRIDE = 65535 * 64;

static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);

float safe_value(float value)
{
    return isfinite(value) ? value : 0.0;
}

float3 safe_rgb(uint index)
{
    float4 p = input_pixels[index];
    return float3(safe_value(p.x), safe_value(p.y), safe_value(p.z));
}

float luma(float3 rgb)
{
    return dot(rgb, LUMA);
}

uint clamped_index(int x, int y)
{
    uint cx = (uint)clamp(x, 0, (int)image_width - 1);
    uint cy = (uint)clamp(y, 0, (int)image_height - 1);
    return cy * image_width + cx;
}

float luma_at(int x, int y)
{
    return luma(safe_rgb(clamped_index(x, y)));
}

[numthreads(64, 1, 1)]
void main(uint3 dispatch_id : SV_DispatchThreadID)
{
    uint index = dispatch_id.x + dispatch_id.y * DISPATCH_ROW_STRIDE;
    if (index >= pixel_count)
    {
        return;
    }

    uint x_u = index % image_width;
    uint y_u = index / image_width;
    int x = (int)x_u;
    int y = (int)y_u;

    float luma_strength = clamp(asfloat(luma_strength_bits), 0.0, 1.0);
    float chroma_strength = clamp(asfloat(chroma_strength_bits), 0.0, 1.0);
    int radius = (int)min(denoise_radius, 5);
    float spatial_sigma = max(asfloat(spatial_sigma_bits), 0.25);
    float range_sigma = max(asfloat(range_sigma_bits), 0.005);
    float edge_protection = max(asfloat(edge_protection_bits), 0.0);
    float epsilon = max(asfloat(epsilon_bits), 1.0e-7);

    if (radius <= 0 || (luma_strength <= 0.0 && chroma_strength <= 0.0))
    {
        float3 passthrough = clamp(safe_rgb(index), 0.0, 1.0);
        output_pixels[index] = float4(passthrough, 1.0);
        return;
    }

    float3 source = safe_rgb(index);
    float center_y = luma(source);

    float dx = luma_at(x + 1, y) - luma_at(x - 1, y);
    float dy = luma_at(x, y + 1) - luma_at(x, y - 1);
    float grad = sqrt(dx * dx + dy * dy);
    float flatness = clamp(1.0 / (1.0 + edge_protection * grad * 24.0), 0.0, 1.0);
    float effective_luma_strength = luma_strength * flatness;
    float effective_chroma_strength = chroma_strength * flatness;

    float inv_two_spatial_sigma2 = 1.0 / (2.0 * spatial_sigma * spatial_sigma);
    float inv_two_range_sigma2 = 1.0 / (2.0 * range_sigma * range_sigma);

    float weight_sum = 0.0;
    float y_sum = 0.0;
    float3 chroma_sum = float3(0.0, 0.0, 0.0);

    for (int oy = -radius; oy <= radius; oy++)
    {
        for (int ox = -radius; ox <= radius; ox++)
        {
            uint neighbor_index = clamped_index(x + ox, y + oy);
            float3 neighbor = safe_rgb(neighbor_index);
            float neighbor_y = luma(neighbor);
            float distance2 = (float)(ox * ox + oy * oy);
            float range_delta = center_y - neighbor_y;
            float weight = exp(-distance2 * inv_two_spatial_sigma2)
                * exp(-(range_delta * range_delta) * inv_two_range_sigma2);

            weight_sum += weight;
            y_sum += neighbor_y * weight;
            chroma_sum += (neighbor - neighbor_y.xxx) * weight;
        }
    }

    float inv_weight = 1.0 / max(weight_sum, epsilon);
    float filtered_y = y_sum * inv_weight;
    float y2 = center_y + effective_luma_strength * (filtered_y - center_y);

    float3 chroma = source - center_y.xxx;
    float3 filtered_chroma = chroma_sum * inv_weight;
    float3 chroma2 = chroma + effective_chroma_strength * (filtered_chroma - chroma);
    float3 denoised = clamp(y2.xxx + chroma2, 0.0, 1.0);

    output_pixels[index] = float4(denoised, 1.0);
}
