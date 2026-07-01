StructuredBuffer<float4> input_d : register(t0);
RWStructuredBuffer<float4> output_p : register(u0);

static const uint DISPATCH_ROW_STRIDE = 65535 * 64;

cbuffer Params : register(b0)
{
    uint count;
    float black_r;
    float black_g;
    float black_b;
    float white_r;
    float white_g;
    float white_b;
    float epsilon;
};

[numthreads(64, 1, 1)]
void main(uint3 tid : SV_DispatchThreadID)
{
    uint idx = tid.x + tid.y * DISPATCH_ROW_STRIDE;
    if (idx >= count)
    {
        return;
    }

    float3 d = input_d[idx].rgb;
    float3 black = float3(black_r, black_g, black_b);
    float3 white = float3(white_r, white_g, white_b);
    float3 denom = max(white - black, float3(epsilon, epsilon, epsilon));
    float3 p = saturate((d - black) / denom);
    output_p[idx] = float4(p, 1.0);
}
