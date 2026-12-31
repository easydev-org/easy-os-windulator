/* P6.2 real D3D11/DXGI probe (DXVK on Vulkan): compiles real HLSL shaders
 * with the official d3dcompiler_47.dll (DXBC), creates a DXVK device on the
 * enumerated llvmpipe adapter, renders a full-screen red triangle into a
 * 64x64 RTV and reads the pixel back. */
#include <windows.h>
#include <d3d11.h>
#include <dxgi1_2.h>
#include <d3dcompiler.h>
#include <stdio.h>
#include <string.h>

typedef HRESULT (WINAPI *PFN_D3DCOMPILE)(LPCVOID, SIZE_T, LPCSTR, const D3D_SHADER_MACRO*, ID3DInclude*, LPCSTR, LPCSTR, UINT, UINT, ID3DBlob**, ID3DBlob**);
typedef HRESULT (WINAPI *PFN_CREATE)(IDXGIAdapter*, D3D_DRIVER_TYPE, HMODULE, UINT, const D3D_FEATURE_LEVEL*, UINT, UINT, ID3D11Device**, D3D_FEATURE_LEVEL*, ID3D11DeviceContext**);

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE dc = LoadLibraryA("d3dcompiler_47.dll");
    HMODULE d3d = LoadLibraryA("d3d11.dll");
    HMODULE dxgi = LoadLibraryA("dxgi.dll");
    PFN_D3DCOMPILE compile = dc ? (PFN_D3DCOMPILE)GetProcAddress(dc, "D3DCompile") : NULL;
    PFN_CREATE create = d3d ? (PFN_CREATE)GetProcAddress(d3d, "D3D11CreateDevice") : NULL;
    typedef HRESULT (WINAPI *PFN_FAC)(REFIID, void**);
    PFN_FAC facf = dxgi ? (PFN_FAC)GetProcAddress(dxgi, "CreateDXGIFactory1") : NULL;
    printf("load d3dcompiler=%d d3d11=%d dxgi=%d\n", compile != 0, create != 0, facf != 0);
    if (!compile || !create || !facf) return 1;
    const char *src =
        "struct VSOut { float4 pos : SV_Position; };\n"
        "VSOut vs_main(uint id : SV_VertexID) {\n"
        "  VSOut o; float2 p[3] = { float2(-1,-1), float2(3,-1), float2(-1,3) };\n"
        "  o.pos = float4(p[id], 0, 1); return o; }\n"
        "float4 ps_main(VSOut i) : SV_Target { return float4(1, 0, 0, 1); }\n";
    ID3DBlob *vsb = NULL, *psb = NULL, *err = NULL;
    HRESULT h1 = compile(src, strlen(src), "s", NULL, NULL, "vs_main", "vs_5_0", 0, 0, &vsb, &err);
    HRESULT h2 = compile(src, strlen(src), "s", NULL, NULL, "ps_main", "ps_5_0", 0, 0, &psb, &err);
    printf("compile vs=%08lx ps=%08lx\n", (unsigned long)h1, (unsigned long)h2);
    if (!vsb || !psb) return 1;
    printf("dxbc vs=%zu ps=%zu magic=%.4s\n", vsb->lpVtbl->GetBufferSize(vsb), psb->lpVtbl->GetBufferSize(psb), (char*)psb->lpVtbl->GetBufferPointer(psb));
    IDXGIFactory1 *fac = NULL; facf(&IID_IDXGIFactory1, (void**)&fac);
    IDXGIAdapter1 *ad = NULL; fac->lpVtbl->EnumAdapters1(fac, 0, &ad);
    ID3D11Device *dev = NULL; ID3D11DeviceContext *ctx = NULL; D3D_FEATURE_LEVEL fl = 0;
    HRESULT hr = create(ad, D3D_DRIVER_TYPE_UNKNOWN, NULL, 0, NULL, 0, 7, &dev, &fl, &ctx);
    printf("device hr=%08lx dev=%d ctx=%d fl=%x\n", (unsigned long)hr, dev != 0, ctx != 0, fl);
    if (!dev || !ctx) return 1;
    D3D11_TEXTURE2D_DESC td; memset(&td, 0, sizeof td);
    td.Width = 64; td.Height = 64; td.MipLevels = 1; td.ArraySize = 1; td.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
    td.SampleDesc.Count = 1; td.Usage = D3D11_USAGE_DEFAULT; td.BindFlags = D3D11_BIND_RENDER_TARGET;
    ID3D11Texture2D *tex = NULL; HRESULT ht = dev->lpVtbl->CreateTexture2D(dev, &td, NULL, &tex);
    ID3D11RenderTargetView *rtv = NULL; HRESULT hv = tex ? dev->lpVtbl->CreateRenderTargetView(dev, (ID3D11Resource*)tex, NULL, &rtv) : E_FAIL;
    printf("rt tex=%08lx rtv=%08lx\n", (unsigned long)ht, (unsigned long)hv);
    if (!rtv) return 1;
    ID3D11VertexShader *vs = NULL; ID3D11PixelShader *ps = NULL;
    HRESULT hvs = dev->lpVtbl->CreateVertexShader(dev, vsb->lpVtbl->GetBufferPointer(vsb), vsb->lpVtbl->GetBufferSize(vsb), NULL, &vs);
    HRESULT hps = dev->lpVtbl->CreatePixelShader(dev, psb->lpVtbl->GetBufferPointer(psb), psb->lpVtbl->GetBufferSize(psb), NULL, &ps);
    printf("shaders vs=%08lx ps=%08lx\n", (unsigned long)hvs, (unsigned long)hps);
    if (!vs || !ps) return 1;
    /* D3D11 requires an input layout for Draw (even with SV_VertexID). */
    D3D11_INPUT_ELEMENT_DESC ied; memset(&ied, 0, sizeof ied);
    ied.SemanticName = "POSITION"; ied.Format = DXGI_FORMAT_R32G32B32_FLOAT; ied.InputSlotClass = D3D11_INPUT_PER_VERTEX_DATA;
    ID3D11InputLayout *il = NULL;
    const char *vsrc =
        "struct VSIn { float3 pos : POSITION; };\n"
        "struct VSOut { float4 pos : SV_Position; };\n"
        "VSOut vs_main(VSIn v) { VSOut o; o.pos = float4(v.pos, 1); return o; }\n";
    ID3DBlob *vsb2 = NULL;
    HRESULT hv2 = compile(vsrc, strlen(vsrc), "s", NULL, NULL, "vs_main", "vs_5_0", 0, 0, &vsb2, &err);
    HRESULT hil = vsb2 ? dev->lpVtbl->CreateInputLayout(dev, &ied, 1, vsb2->lpVtbl->GetBufferPointer(vsb2), vsb2->lpVtbl->GetBufferSize(vsb2), &il) : E_FAIL;
    printf("inputlayout vs2=%08lx il=%08lx\n", (unsigned long)hv2, (unsigned long)hil);
    if (!il) return 1;
    ID3D11VertexShader *vs2 = NULL;
    dev->lpVtbl->CreateVertexShader(dev, vsb2->lpVtbl->GetBufferPointer(vsb2), vsb2->lpVtbl->GetBufferSize(vsb2), NULL, &vs2);
    if (!vs2) return 1;
    vs = vs2;
    /* clockwise in D3D clip space: the default rasterizer culls back faces and
       treats clockwise as front-facing (FrontCounterClockwise = FALSE). */
    struct { float x, y, z; } verts[3] = { { -1.0f, -1.0f, 0 }, { -1.0f, 3.0f, 0 }, { 3.0f, -1.0f, 0 } };
    D3D11_BUFFER_DESC bd; memset(&bd, 0, sizeof bd);
    bd.ByteWidth = sizeof verts; bd.Usage = D3D11_USAGE_DEFAULT; bd.BindFlags = D3D11_BIND_VERTEX_BUFFER;
    D3D11_SUBRESOURCE_DATA srd; memset(&srd, 0, sizeof srd); srd.pSysMem = verts;
    ID3D11Buffer *vb = NULL;
    HRESULT hvb = dev->lpVtbl->CreateBuffer(dev, &bd, &srd, &vb);
    printf("vb=%08lx\n", (unsigned long)hvb);
    if (!vb) return 1;
    ID3D11RenderTargetView *rtvs[1] = { rtv };
    ctx->lpVtbl->OMSetRenderTargets(ctx, 1, rtvs, NULL);
    float clear[4] = { 0.0f, 0.0f, 0.25f, 1.0f };
    ctx->lpVtbl->ClearRenderTargetView(ctx, rtv, clear);
    D3D11_VIEWPORT vp; memset(&vp, 0, sizeof vp); vp.Width = 64; vp.Height = 64; vp.MaxDepth = 1.0f;
    ctx->lpVtbl->RSSetViewports(ctx, 1, &vp);
    ctx->lpVtbl->IASetInputLayout(ctx, il);
    UINT stride = sizeof(verts[0]), off = 0;
    ID3D11Buffer *vbs[1] = { vb };
    ctx->lpVtbl->IASetVertexBuffers(ctx, 0, 1, vbs, &stride, &off);
    ctx->lpVtbl->VSSetShader(ctx, vs, NULL, 0);
    ctx->lpVtbl->PSSetShader(ctx, ps, NULL, 0);
    ctx->lpVtbl->IASetPrimitiveTopology(ctx, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    ctx->lpVtbl->Draw(ctx, 3, 0);
    ctx->lpVtbl->Flush(ctx);
    printf("draw issued, ctx=%p\n", (void*)ctx);
    D3D11_TEXTURE2D_DESC st = td; st.Usage = D3D11_USAGE_STAGING; st.BindFlags = 0; st.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
    ID3D11Texture2D *stage = NULL; dev->lpVtbl->CreateTexture2D(dev, &st, NULL, &stage);
    if (stage) ctx->lpVtbl->CopyResource(ctx, (ID3D11Resource*)stage, (ID3D11Resource*)tex);
    D3D11_MAPPED_SUBRESOURCE ms; memset(&ms, 0, sizeof ms);
    HRESULT hm = stage ? ctx->lpVtbl->Map(ctx, (ID3D11Resource*)stage, 0, D3D11_MAP_READ, 0, &ms) : E_FAIL;
    int ok = 0;
    if (hm == 0 && ms.pData) {
        unsigned char *p = (unsigned char*)ms.pData + 32 * ms.RowPitch + 32 * 4;
        int reds = 0, clears = 0;
        for (int y = 0; y < 64; y++) for (int x = 0; x < 64; x++) {
            unsigned char *q = (unsigned char*)ms.pData + y * ms.RowPitch + x * 4;
            if (q[0] > 200 && q[1] < 60 && q[2] < 60) reds++;
            if (q[0] < 20 && q[1] < 20 && q[2] > 40 && q[2] < 90) clears++;
        }
        printf("map hr=%08lx pitch=%u center=%u,%u,%u reds=%d clears=%d\n", (unsigned long)hm, (unsigned)ms.RowPitch, p[0], p[1], p[2], reds, clears);
        ok = p[0] > 200 && p[1] < 60 && p[2] < 60;
        ctx->lpVtbl->Unmap(ctx, (ID3D11Resource*)stage, 0);
    }
    printf("dxvk-d3d11-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
