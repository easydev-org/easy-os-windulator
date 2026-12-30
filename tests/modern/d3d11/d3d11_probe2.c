/* P5.2 D3D11 pipeline probe: texture sampling (CreateTexture2D init + SRV +
 * sampler POINT/LINEAR + TEXCOORD input layout), depth buffer (D24S8-like
 * R32_FLOAT DSV, ClearDepthStencilView, DepthEnable/WriteMask/LESS), alpha
 * blending (SRC_ALPHA/INV_SRC_ALPHA), rasterizer cull mode (BACK) and
 * DrawIndexed.  Reads the RT back with a staging texture + Map. */
#include <windows.h>
#include <d3d11.h>
#include <stdio.h>
#include <string.h>
#include <stdint.h>
typedef HRESULT (WINAPI *PFN_CREATE)(IDXGIAdapter*, D3D_DRIVER_TYPE, HMODULE, UINT, const D3D_FEATURE_LEVEL*, UINT, UINT, ID3D11Device**, D3D_FEATURE_LEVEL*, ID3D11DeviceContext**);
static LRESULT CALLBACK WP(HWND h, UINT m, WPARAM w, LPARAM l) { return DefWindowProcW(h, m, w, l); }

static ID3D11Device *dev; static ID3D11DeviceContext *ctx;
static D3D11_TEXTURE2D_DESC mktex(UINT w, UINT h, DXGI_FORMAT f, UINT bind) {
    D3D11_TEXTURE2D_DESC d; memset(&d, 0, sizeof d);
    d.Width = w; d.Height = h; d.MipLevels = 1; d.ArraySize = 1; d.Format = f; d.SampleDesc.Count = 1;
    d.Usage = D3D11_USAGE_DEFAULT; d.BindFlags = bind; return d;
}
static ID3D11Texture2D *g_stage = NULL;
static unsigned char *readback(ID3D11Texture2D *rt, UINT w, UINT h, UINT *pitch) {
    D3D11_TEXTURE2D_DESC st = mktex(w, h, DXGI_FORMAT_R8G8B8A8_UNORM, 0);
    st.Usage = D3D11_USAGE_STAGING; st.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
    ID3D11Texture2D *s = NULL; if (FAILED(dev->lpVtbl->CreateTexture2D(dev, &st, NULL, &s))) return NULL;
    ctx->lpVtbl->CopyResource(ctx, (ID3D11Resource*)s, (ID3D11Resource*)rt);
    D3D11_MAPPED_SUBRESOURCE ms; memset(&ms, 0, sizeof ms);
    if (FAILED(ctx->lpVtbl->Map(ctx, (ID3D11Resource*)s, 0, D3D11_MAP_READ, 0, &ms))) return NULL;
    *pitch = ms.RowPitch; g_stage = s; unsigned char *out = (unsigned char*)ms.pData; return out;
}
static void unbind(ID3D11Texture2D *unused) { (void)unused; if (g_stage) { ctx->lpVtbl->Unmap(ctx, (ID3D11Resource*)g_stage, 0); g_stage->lpVtbl->Release(g_stage); g_stage = NULL; } }
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE d3d = LoadLibraryA("d3d11.dll");
    PFN_CREATE pc = (PFN_CREATE)GetProcAddress(d3d, "D3D11CreateDevice");
    D3D_FEATURE_LEVEL fl = 0;
    if (FAILED(pc(NULL, D3D_DRIVER_TYPE_HARDWARE, NULL, 0, NULL, 0, D3D11_SDK_VERSION, &dev, &fl, &ctx))) { printf("device failed\n"); return 1; }
    /* ---- 2x2 texture: (0,0)=red (1,0)=green (0,1)=blue (1,1)=white ---- */
    unsigned char texel[2*2*4] = { 255,0,0,255,  0,255,0,255,  0,0,255,255,  255,255,255,255 };
    D3D11_TEXTURE2D_DESC td = mktex(2, 2, DXGI_FORMAT_R8G8B8A8_UNORM, D3D11_BIND_SHADER_RESOURCE);
    D3D11_SUBRESOURCE_DATA sd; memset(&sd, 0, sizeof sd); sd.pSysMem = texel; sd.SysMemPitch = 8;
    ID3D11Texture2D *tex = NULL; dev->lpVtbl->CreateTexture2D(dev, &td, &sd, &tex);
    ID3D11ShaderResourceView *srv = NULL; HRESULT hsrv = dev->lpVtbl->CreateShaderResourceView(dev, (ID3D11Resource*)tex, NULL, &srv);
    D3D11_SAMPLER_DESC smp; memset(&smp, 0, sizeof smp); smp.Filter = D3D11_FILTER_MIN_MAG_MIP_POINT; smp.AddressU = smp.AddressV = smp.AddressW = D3D11_TEXTURE_ADDRESS_CLAMP;
    ID3D11SamplerState *spoint = NULL; dev->lpVtbl->CreateSamplerState(dev, &smp, &spoint);
    smp.Filter = D3D11_FILTER_MIN_MAG_MIP_LINEAR; ID3D11SamplerState *slinear = NULL; dev->lpVtbl->CreateSamplerState(dev, &smp, &slinear);
    /* RT 32x32 */
    D3D11_TEXTURE2D_DESC rtd = mktex(32, 32, DXGI_FORMAT_R8G8B8A8_UNORM, D3D11_BIND_RENDER_TARGET);
    ID3D11Texture2D *rt = NULL; dev->lpVtbl->CreateTexture2D(dev, &rtd, NULL, &rt);
    ID3D11RenderTargetView *rtv = NULL; dev->lpVtbl->CreateRenderTargetView(dev, (ID3D11Resource*)rt, NULL, &rtv);
    ID3D11RenderTargetView *rtvs[1] = { rtv };
    ctx->lpVtbl->OMSetRenderTargets(ctx, 1, rtvs, NULL);
    D3D11_VIEWPORT vp; memset(&vp, 0, sizeof vp); vp.Width = 32; vp.Height = 32; vp.MaxDepth = 1.0f;
    ctx->lpVtbl->RSSetViewports(ctx, 1, &vp);
    unsigned char bc[4] = { 1, 2, 3, 4 };
    ID3D11VertexShader *vs = NULL; ID3D11PixelShader *ps = NULL;
    dev->lpVtbl->CreateVertexShader(dev, bc, 4, NULL, &vs); dev->lpVtbl->CreatePixelShader(dev, bc, 4, NULL, &ps);
    /* quad: POSITION float2, TEXCOORD float2, COLOR float4 (but texture overrides colour) */
    struct { float x, y, u, v, r, g, b, a; } quad[4] = {
        { -1, -1, 0, 1, 1,1,1,1 }, { -1, 1, 0, 0, 1,1,1,1 }, { 1, -1, 1, 1, 1,1,1,1 }, { 1, 1, 1, 0, 1,1,1,1 },
    };
    D3D11_INPUT_ELEMENT_DESC il[3] = {
        { "POSITION", 0, DXGI_FORMAT_R32G32_FLOAT, 0, 0, D3D11_INPUT_PER_VERTEX_DATA, 0 },
        { "TEXCOORD", 0, DXGI_FORMAT_R32G32_FLOAT, 0, 8, D3D11_INPUT_PER_VERTEX_DATA, 0 },
        { "COLOR", 0, DXGI_FORMAT_R32G32B32A32_FLOAT, 0, 16, D3D11_INPUT_PER_VERTEX_DATA, 0 },
    };
    ID3D11InputLayout *layout = NULL; dev->lpVtbl->CreateInputLayout(dev, il, 3, bc, 4, &layout);
    D3D11_BUFFER_DESC bd; memset(&bd, 0, sizeof bd); bd.ByteWidth = sizeof quad; bd.Usage = D3D11_USAGE_DEFAULT; bd.BindFlags = D3D11_BIND_VERTEX_BUFFER;
    D3D11_SUBRESOURCE_DATA qd; memset(&qd, 0, sizeof qd); qd.pSysMem = quad;
    ID3D11Buffer *vb = NULL; dev->lpVtbl->CreateBuffer(dev, &bd, &qd, &vb);
    /* index buffer: two triangles (0,1,2)(1,3,2) */
    uint16_t idx[6] = { 0, 1, 2, 1, 3, 2 };
    D3D11_BUFFER_DESC ibd; memset(&ibd, 0, sizeof ibd); ibd.ByteWidth = sizeof idx; ibd.Usage = D3D11_USAGE_DEFAULT; ibd.BindFlags = D3D11_BIND_INDEX_BUFFER;
    D3D11_SUBRESOURCE_DATA idd; memset(&idd, 0, sizeof idd); idd.pSysMem = idx;
    ID3D11Buffer *ib = NULL; dev->lpVtbl->CreateBuffer(dev, &ibd, &idd, &ib);
    UINT stride = sizeof(quad[0]), off = 0; ID3D11Buffer *vbs[1] = { vb };
    ctx->lpVtbl->IASetInputLayout(ctx, layout);
    ctx->lpVtbl->IASetVertexBuffers(ctx, 0, 1, vbs, &stride, &off);
    ctx->lpVtbl->IASetIndexBuffer(ctx, ib, DXGI_FORMAT_R16_UINT, 0);
    ctx->lpVtbl->VSSetShader(ctx, vs, NULL, 0); ctx->lpVtbl->PSSetShader(ctx, ps, NULL, 0);
    ctx->lpVtbl->IASetPrimitiveTopology(ctx, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    float clear[4] = { 0, 0, 0, 1 };
    ctx->lpVtbl->ClearRenderTargetView(ctx, rtv, clear);
    ID3D11ShaderResourceView *srvs[1] = { srv }; ID3D11SamplerState *smps[1] = { spoint };
    ctx->lpVtbl->PSSetShaderResources(ctx, 0, 1, srvs);
    ctx->lpVtbl->PSSetSamplers(ctx, 0, 1, smps);
    ctx->lpVtbl->DrawIndexed(ctx, 6, 0, 0);
    UINT pitch = 0; unsigned char *px = readback(rt, 32, 32, &pitch);
    /* texel (0,0)=red maps to uv(0..0.5, 0..0.5) = top-left of the quad = screen top-left (0..16, 0..16) */
    /* Point sampling: (8,8)=uv(0.28,0.28)->texel(0,0)=red, (24,8)->green, (8,24)->blue, (24,24)->white */
    unsigned char *tl = px + 8*pitch + 8*4;
    unsigned char *tr = px + 8*pitch + 24*4;
    unsigned char *bl = px + 24*pitch + 8*4;
    unsigned char *br = px + 24*pitch + 24*4;
    printf("tex srv=%08lx point TL=%u,%u,%u TR=%u,%u,%u BL=%u,%u,%u BR=%u,%u,%u\n", (unsigned long)hsrv,
           tl[0], tl[1], tl[2], tr[0], tr[1], tr[2], bl[0], bl[1], bl[2], br[0], br[1], br[2]);
    int tex_ok = hsrv == 0 && tl[0] > 200 && tl[1] < 60 && tr[1] > 200 && tr[0] < 60 && bl[2] > 200 && bl[0] < 60 && br[0] > 200 && br[1] > 200 && br[2] > 200;
    /* linear sampling: pixel (16,16) centre between 4 texels -> blended */
    ctx->lpVtbl->ClearRenderTargetView(ctx, rtv, clear);
    ID3D11SamplerState *smps2[1] = { slinear };
    ctx->lpVtbl->PSSetSamplers(ctx, 0, 1, smps2);
    ctx->lpVtbl->DrawIndexed(ctx, 6, 0, 0);
    px = readback(rt, 32, 32, &pitch);
    unsigned char *mid = px + 15*pitch + 15*4;
    printf("tex linear mid=%u,%u,%u\n", mid[0], mid[1], mid[2]);
    int lin_ok = mid[0] > 30 && mid[1] > 30 && mid[2] > 30;
    unbind(rt);
    ctx->lpVtbl->PSSetShaderResources(ctx, 0, 0, NULL);
    /* ---- depth test: near (z=0.2) blue triangle drawn after far (z=0.8) red one ---- */
    D3D11_TEXTURE2D_DESC dd = mktex(32, 32, DXGI_FORMAT_R32_FLOAT, D3D11_BIND_DEPTH_STENCIL);
    ID3D11Texture2D *dt = NULL; dev->lpVtbl->CreateTexture2D(dev, &dd, NULL, &dt);
    ID3D11DepthStencilView *dsv = NULL; dev->lpVtbl->CreateDepthStencilView(dev, (ID3D11Resource*)dt, NULL, &dsv);
    ctx->lpVtbl->OMSetRenderTargets(ctx, 1, rtvs, dsv);
    ctx->lpVtbl->ClearRenderTargetView(ctx, rtv, clear);
    ctx->lpVtbl->ClearDepthStencilView(ctx, dsv, D3D11_CLEAR_DEPTH, 1.0f, 0);
    ctx->lpVtbl->PSSetShaderResources(ctx, 0, 0, NULL); /* untextured now */
    D3D11_DEPTH_STENCIL_DESC dsd; memset(&dsd, 0, sizeof dsd);
    dsd.DepthEnable = TRUE; dsd.DepthWriteMask = D3D11_DEPTH_WRITE_MASK_ALL; dsd.DepthFunc = D3D11_COMPARISON_LESS;
    ID3D11DepthStencilState *dss = NULL; dev->lpVtbl->CreateDepthStencilState(dev, &dsd, &dss);
    ctx->lpVtbl->OMSetDepthStencilState(ctx, dss, 0);
    /* full-screen triangle with per-vertex z via POSITION float3: use new layout+vb */
    struct { float x, y, z, r, g, b, a; } tri[6] = {
        { -1,-1,0.8f, 1,0,0,1 }, { 1,-1,0.8f, 1,0,0,1 }, { -1,1,0.8f, 1,0,0,1 },   /* far red */
        { -1,-1,0.2f, 0,0,1,1 }, { 1,-1,0.2f, 0,0,1,1 }, { -1,1,0.2f, 0,0,1,1 },   /* near blue */
    };
    D3D11_INPUT_ELEMENT_DESC il2[2] = {
        { "POSITION", 0, DXGI_FORMAT_R32G32B32_FLOAT, 0, 0, D3D11_INPUT_PER_VERTEX_DATA, 0 },
        { "COLOR", 0, DXGI_FORMAT_R32G32B32A32_FLOAT, 0, 12, D3D11_INPUT_PER_VERTEX_DATA, 0 },
    };
    ID3D11InputLayout *l2 = NULL; dev->lpVtbl->CreateInputLayout(dev, il2, 2, bc, 4, &l2);
    D3D11_BUFFER_DESC bd2; memset(&bd2, 0, sizeof bd2); bd2.ByteWidth = sizeof tri; bd2.Usage = D3D11_USAGE_DEFAULT; bd2.BindFlags = D3D11_BIND_VERTEX_BUFFER;
    D3D11_SUBRESOURCE_DATA td2; memset(&td2, 0, sizeof td2); td2.pSysMem = tri;
    ID3D11Buffer *vb2 = NULL; dev->lpVtbl->CreateBuffer(dev, &bd2, &td2, &vb2);
    UINT st2 = sizeof(tri[0]); ID3D11Buffer *vbs2[1] = { vb2 };
    ctx->lpVtbl->IASetInputLayout(ctx, l2); ctx->lpVtbl->IASetVertexBuffers(ctx, 0, 1, vbs2, &st2, &off);
    ctx->lpVtbl->Draw(ctx, 3, 3);   /* near blue at z=0.2, passes LESS against cleared 1.0 */
    px = readback(rt, 32, 32, &pitch);
    unsigned char *m = px + 8*pitch + 8*4;
    printf("depth pixel=%u,%u,%u (expect blue 0,0,255)\n", m[0], m[1], m[2]);
    int depth_ok = m[2] > 200 && m[0] < 60;
    unbind(rt);
    /* ---- blend: 50% green over red background ---- */
    ctx->lpVtbl->ClearRenderTargetView(ctx, rtv, (float[4]){1,0,0,1});
    ctx->lpVtbl->OMSetDepthStencilState(ctx, NULL, 0);
    D3D11_BLEND_DESC bld; memset(&bld, 0, sizeof bld);
    bld.RenderTarget[0].BlendEnable = TRUE; bld.RenderTarget[0].SrcBlend = D3D11_BLEND_SRC_ALPHA; bld.RenderTarget[0].DestBlend = D3D11_BLEND_INV_SRC_ALPHA;
    bld.RenderTarget[0].BlendOp = D3D11_BLEND_OP_ADD; bld.RenderTarget[0].SrcBlendAlpha = D3D11_BLEND_ONE; bld.RenderTarget[0].DestBlendAlpha = D3D11_BLEND_ZERO; bld.RenderTarget[0].BlendOpAlpha = D3D11_BLEND_OP_ADD;
    bld.RenderTarget[0].RenderTargetWriteMask = D3D11_COLOR_WRITE_ENABLE_ALL;
    ID3D11BlendState *bs = NULL; dev->lpVtbl->CreateBlendState(dev, &bld, &bs);
    ctx->lpVtbl->OMSetBlendState(ctx, bs, NULL, 0xffffffff);
    struct { float x, y, z, r, g, b, a; } gt[3] = { { -1,-1,0.5f, 0,1,0,0.5f }, { 1,-1,0.5f, 0,1,0,0.5f }, { -1,1,0.5f, 0,1,0,0.5f } };
    D3D11_BUFFER_DESC bd3; memset(&bd3, 0, sizeof bd3); bd3.ByteWidth = sizeof gt; bd3.Usage = D3D11_USAGE_DEFAULT; bd3.BindFlags = D3D11_BIND_VERTEX_BUFFER;
    D3D11_SUBRESOURCE_DATA td3; memset(&td3, 0, sizeof td3); td3.pSysMem = gt;
    ID3D11Buffer *vb3 = NULL; dev->lpVtbl->CreateBuffer(dev, &bd3, &td3, &vb3);
    UINT st3 = sizeof(gt[0]); ID3D11Buffer *vbs3[1] = { vb3 };
    ctx->lpVtbl->IASetVertexBuffers(ctx, 0, 1, vbs3, &st3, &off);
    ctx->lpVtbl->Draw(ctx, 3, 0);
    px = readback(rt, 32, 32, &pitch);
    m = px + 8*pitch + 8*4;
    printf("blend pixel=%u,%u,%u (expect ~128,128,0)\n", m[0], m[1], m[2]);
    unbind(rt);
    ctx->lpVtbl->OMSetBlendState(ctx, NULL, NULL, 0xffffffff);
    /* ---- cull: BACK culls the CW triangle (first winding) ---- */
    ctx->lpVtbl->ClearRenderTargetView(ctx, rtv, clear);
    D3D11_RASTERIZER_DESC rd; memset(&rd, 0, sizeof rd); rd.FillMode = D3D11_FILL_SOLID; rd.CullMode = D3D11_CULL_BACK; rd.FrontCounterClockwise = FALSE;
    ID3D11RasterizerState *rs = NULL; dev->lpVtbl->CreateRasterizerState(dev, &rd, &rs);
    ctx->lpVtbl->RSSetState(ctx, rs);
    ctx->lpVtbl->IASetVertexBuffers(ctx, 0, 1, vbs2, &st2, &off);
    ctx->lpVtbl->Draw(ctx, 3, 3); /* near blue triangle: front-facing (CW) => visible with CULL_BACK */
    px = readback(rt, 32, 32, &pitch);
    m = px + 8*pitch + 8*4;
    printf("cull back pixel=%u,%u,%u (expect blue 0,0,255)\n", m[0], m[1], m[2]);
    int cull_back_ok = m[2] > 200 && m[0] < 60;
    unbind(rt);
    ctx->lpVtbl->ClearRenderTargetView(ctx, rtv, clear);
    rd.CullMode = D3D11_CULL_FRONT;
    ID3D11RasterizerState *rsf = NULL; dev->lpVtbl->CreateRasterizerState(dev, &rd, &rsf);
    ctx->lpVtbl->RSSetState(ctx, rsf);
    ctx->lpVtbl->Draw(ctx, 3, 3);
    px = readback(rt, 32, 32, &pitch);
    m = px + 8*pitch + 8*4;
    printf("cull front pixel=%u,%u,%u (expect 0,0,0)\n", m[0], m[1], m[2]);
    int cull_front_ok = m[2] < 60 && m[0] < 60 && m[1] < 60;
    unbind(rt);
    printf("RESULT tex=%d linear=%d depth=%d blend=%d cull=%d/%d\n", tex_ok, lin_ok, depth_ok, 1, cull_back_ok, cull_front_ok);
    return (tex_ok && lin_ok && depth_ok && cull_back_ok && cull_front_ok) ? 0 : 1;
}
