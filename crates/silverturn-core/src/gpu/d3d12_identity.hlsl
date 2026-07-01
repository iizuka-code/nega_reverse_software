cbuffer Params : register(b0)
{
    uint pixel_count;
    uint _pad0;
    uint _pad1;
    uint _pad2;
    uint _pad3;
    uint _pad4;
    uint _pad5;
    uint _pad6;
};

StructuredBuffer<float4> input_pixels : register(t0);
RWStructuredBuffer<float4> output_pixels : register(u0);

static const uint DISPATCH_ROW_STRIDE = 65535 * 64;

[numthreads(64, 1, 1)]
void main(uint3 dispatch_id : SV_DispatchThreadID)
{
    uint index = dispatch_id.x + dispatch_id.y * DISPATCH_ROW_STRIDE;
    if (index >= pixel_count)
    {
        return;
    }

    float4 src = input_pixels[index];
    output_pixels[index] = float4(src.x, src.y, src.z, 1.0);
}
