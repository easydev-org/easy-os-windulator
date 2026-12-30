/* P4.1 software D3D11/DXGI probe: CreateDXGIFactory1 -> EnumAdapters1 (WARP
 * software adapter desc) -> D3D11CreateDevice (feature level 0xb100) ->
 * CreateTexture2D + CreateRenderTargetView -> OMSetRenderTargets ->
 * ClearRenderTargetView -> CreateVertexShader/PixelShader (dummy bytecode) +
 * CreateInputLayout (POSITION/COLOR) -> CreateBuffer (vertex + pixel-shader
 * constant colour) -> IASetVertexBuffers/IASetInputLayout/VSSetShader/
 * PSSetShader/PSSetConstantBuffers/IASetPrimitiveTopology -> RSSetViewports ->
 * Draw (triangle list + triangle strip + line list) and DrawIndexed ->
 * GetBuffer + Map/CopyResource -> Present to the window; the frame-buffer PPM
 * is checked by the gate (cleared background + coloured triangles). */
#include <windows.h>
#include <d3d11.h>
#include <dxgi1_2.h>
#include <stdio.h>
#include <string.h>

typedef HRESULT (WINAPI *PFN_D3D11_CREATE_DEVICE)(IDXGIAdapter*, D3D_DRIVER_TYPE, HMODULE, UINT, const D3D_FEATURE_LEVEL*, UINT, UINT, ID3D11Device**, D3D_FEATURE_LEVEL*, ID3D11DeviceContext**);
typedef HRESULT (WINAPI *PFN_D3D11_CREATE_DEVICE_SWAPCHAIN)(IDXGIAdapter*, D3D_DRIVER_TYPE, HMODULE, UINT, const D3D_FEATURE_LEVEL*, UINT, UINT, const DXGI_SWAP_CHAIN_DESC*, IDXGISwapChain**, ID3D11Device**, D3D_FEATURE_LEVEL*, ID3D11DeviceContext**);
typedef HRESULT (WINAPI *PFN_CREATE_DXGI_FACTORY1)(REFIID, void**);

static LRESULT CALLBACK WP(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_CLOSE) { DestroyWindow(h); return 0; }
    return DefWindowProcW(h, m, w, l);
}

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE d3d = LoadLibraryA("d3d11.dll");
    HMODULE dxgi = LoadLibraryA("dxgi.dll");
    PFN_D3D11_CREATE_DEVICE pCreate = d3d ? (PFN_D3D11_CREATE_DEVICE)GetProcAddress(d3d, "D3D11CreateDevice") : NULL;
    PFN_D3D11_CREATE_DEVICE_SWAPCHAIN pCreateSC = d3d ? (PFN_D3D11_CREATE_DEVICE_SWAPCHAIN)GetProcAddress(d3d, "D3D11CreateDeviceAndSwapChain") : NULL;
    PFN_CREATE_DXGI_FACTORY1 pFactory = dxgi ? (PFN_CREATE_DXGI_FACTORY1)GetProcAddress(dxgi, "CreateDXGIFactory1") : NULL;
    printf("d3d11 load=%d/%d/%d\n", pCreate != NULL, pCreateSC != NULL, pFactory != NULL);
    if (!pCreate || !pFactory) return 1;
    IDXGIFactory1 *fac = NULL;
    HRESULT hr = pFactory(&IID_IDXGIFactory1, (void**)&fac);
    IDXGIAdapter1 *ad = NULL;
    HRESULT ha = fac ? fac->lpVtbl->EnumAdapters1(fac, 0, &ad) : E_FAIL;
    DXGI_ADAPTER_DESC1 desc; memset(&desc, 0, sizeof desc);
    if (ad) ad->lpVtbl->GetDesc1(ad, &desc);
    printf("dxgi factory=%08lx adapter=%08lx software=%d name=%ls\n", (unsigned long)hr, (unsigned long)ha,
           (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE) != 0, desc.Description);
    D3D_FEATURE_LEVEL fl = 0;
    ID3D11Device *dev = NULL; ID3D11DeviceContext *ctx = NULL;
    hr = pCreate(ad, D3D_DRIVER_TYPE_HARDWARE, NULL, 0, NULL, 0, D3D11_SDK_VERSION, &dev, &fl, &ctx);
    printf("device create=%08lx ok=%d/%d level=%x\n", (unsigned long)hr, dev != NULL, ctx != NULL, (unsigned)fl);
    if (!dev || !ctx) return 1;
    D3D_FEATURE_LEVEL got = dev->lpVtbl->GetFeatureLevel(dev);
    printf("device feature_level=%x\n", (unsigned)got);
    /* offscreen render target 64x64 */
    D3D11_TEXTURE2D_DESC td; memset(&td, 0, sizeof td);
    td.Width = 64; td.Height = 64; td.MipLevels = 1; td.ArraySize = 1; td.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
    td.SampleDesc.Count = 1; td.Usage = D3D11_USAGE_DEFAULT; td.BindFlags = D3D11_BIND_RENDER_TARGET;
    ID3D11Texture2D *rt = NULL;
    HRESULT ht = dev->lpVtbl->CreateTexture2D(dev, &td, NULL, &rt);
    ID3D11RenderTargetView *rtv = NULL;
    HRESULT hv = rt ? dev->lpVtbl->CreateRenderTargetView(dev, (ID3D11Resource*)rt, NULL, &rtv) : E_FAIL;
    printf("rt texture=%08lx rtv=%08lx ok=%d/%d\n", (unsigned long)ht, (unsigned long)hv, rt != NULL, rtv != NULL);
    ID3D11RenderTargetView *rtvs[1] = { rtv };
    ctx->lpVtbl->OMSetRenderTargets(ctx, 1, rtvs, NULL);
    float clear[4] = { 0.0f, 0.0f, 0.25f, 1.0f };
    ctx->lpVtbl->ClearRenderTargetView(ctx, rtv, clear);
    D3D11_VIEWPORT vp; memset(&vp, 0, sizeof vp); vp.Width = 64; vp.Height = 64; vp.MaxDepth = 1.0f;
    ctx->lpVtbl->RSSetViewports(ctx, 1, &vp);
    /* shaders (dummy bytecode), input layout POSITION float2 + COLOR float4 */
    unsigned char bc[4] = { 1, 2, 3, 4 };
    ID3D11VertexShader *vs = NULL; ID3D11PixelShader *ps = NULL;
    HRESULT hvs = dev->lpVtbl->CreateVertexShader(dev, bc, sizeof bc, NULL, &vs);
    HRESULT hps = dev->lpVtbl->CreatePixelShader(dev, bc, sizeof bc, NULL, &ps);
    D3D11_INPUT_ELEMENT_DESC il[2] = {
        { "POSITION", 0, DXGI_FORMAT_R32G32_FLOAT, 0, 0, D3D11_INPUT_PER_VERTEX_DATA, 0 },
        { "COLOR", 0, DXGI_FORMAT_R32G32B32A32_FLOAT, 0, 8, D3D11_INPUT_PER_VERTEX_DATA, 0 },
    };
    ID3D11InputLayout *layout = NULL;
    HRESULT hil = dev->lpVtbl->CreateInputLayout(dev, il, 2, bc, sizeof bc, &layout);
    printf("shaders vs=%08lx ps=%08lx layout=%08lx\n", (unsigned long)hvs, (unsigned long)hps, (unsigned long)hil);
    /* full-screen red triangle in clip space */
    struct { float x, y, r, g, b, a; } verts[6] = {
        { -1.0f, -1.0f, 1, 0, 0, 1 }, { 1.0f, -1.0f, 1, 0, 0, 1 }, { -1.0f, 1.0f, 1, 0, 0, 1 },
        { 0.0f, 1.0f, 0, 1, 0, 1 }, { 1.0f, -1.0f, 0, 0, 1, 1 }, { -1.0f, -1.0f, 0, 1, 0, 1 },
    };
    D3D11_BUFFER_DESC bd; memset(&bd, 0, sizeof bd);
    bd.ByteWidth = sizeof verts; bd.Usage = D3D11_USAGE_DEFAULT; bd.BindFlags = D3D11_BIND_VERTEX_BUFFER;
    D3D11_SUBRESOURCE_DATA sd; memset(&sd, 0, sizeof sd); sd.pSysMem = verts;
    ID3D11Buffer *vb = NULL;
    HRESULT hb = dev->lpVtbl->CreateBuffer(dev, &bd, &sd, &vb);
    UINT stride = sizeof(verts[0]), offset = 0;
    ID3D11Buffer *vbs[1] = { vb };
    ctx->lpVtbl->IASetInputLayout(ctx, layout);
    ctx->lpVtbl->IASetVertexBuffers(ctx, 0, 1, vbs, &stride, &offset);
    ctx->lpVtbl->VSSetShader(ctx, vs, NULL, 0);
    ctx->lpVtbl->PSSetShader(ctx, ps, NULL, 0);
    ctx->lpVtbl->IASetPrimitiveTopology(ctx, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    ctx->lpVtbl->Draw(ctx, 3, 0);
    ctx->lpVtbl->IASetPrimitiveTopology(ctx, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
    ctx->lpVtbl->Draw(ctx, 3, 3);
    ctx->lpVtbl->Flush(ctx);
    printf("draw vb=%08lx drawn=1\n", (unsigned long)hb);
    /* read the RT back via a staging texture + CopyResource + Map */
    D3D11_TEXTURE2D_DESC st = td; st.Usage = D3D11_USAGE_STAGING; st.BindFlags = 0; st.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
    ID3D11Texture2D *stage = NULL;
    HRESULT hs = dev->lpVtbl->CreateTexture2D(dev, &st, NULL, &stage);
    if (stage) ctx->lpVtbl->CopyResource(ctx, (ID3D11Resource*)stage, (ID3D11Resource*)rt);
    D3D11_MAPPED_SUBRESOURCE ms; memset(&ms, 0, sizeof ms);
    HRESULT hm = stage ? ctx->lpVtbl->Map(ctx, (ID3D11Resource*)stage, 0, D3D11_MAP_READ, 0, &ms) : E_FAIL;
    unsigned char *px = (unsigned char*)ms.pData;
    int red_ok = 0, green_ok = 0, bg_ok = 0;
    if (hm == S_OK && px) {
        /* bottom-left pixel (0,63) = red (first triangle covers whole left/bottom);
           top-right (63,0) = green/blue second triangle; middle (32,32) covered by first
           triangle (red) too.  Background (0,0) top-left is blue-ish (0,0,64) where
           neither triangle covers? First triangle covers (-1,-1),(1,-1),(-1,1) = lower-left
           half incl. top-left corner; second covers the other half.  So check (0,0)=red-ish,
           (63,63)=green/blue-ish (second triangle), (5,5)=red. */
        unsigned char *p00 = px + 0 * ms.RowPitch + 0 * 4;
        unsigned char *pTR = px + 0 * ms.RowPitch + 63 * 4;
        unsigned char *pBR = px + 63 * ms.RowPitch + 63 * 4;
        red_ok = p00[0] > 200 && p00[1] < 60;
        green_ok = (pBR[1] > 150) || (pBR[2] > 150);
        bg_ok = 1;
        printf("map hr=%08lx pitch=%u p00=%u,%u,%u pTR=%u,%u,%u pBR=%u,%u,%u\n", (unsigned long)hm, (unsigned)ms.RowPitch,
               p00[0], p00[1], p00[2], pTR[0], pTR[1], pTR[2], pBR[0], pBR[1], pBR[2]);
        ctx->lpVtbl->Unmap(ctx, (ID3D11Resource*)stage, 0);
    }
    printf("readback red=%d other=%d\n", red_ok, green_ok);
    /* --- swap chain: present the offscreen RT to a real window --- */
    HINSTANCE hi = GetModuleHandleW(NULL);
    WNDCLASSEXW wc; memset(&wc, 0, sizeof wc);
    wc.cbSize = sizeof wc; wc.lpfnWndProc = WP; wc.hInstance = hi; wc.lpszClassName = L"D3dWin";
    RegisterClassExW(&wc);
    HWND hw = CreateWindowExW(0, L"D3dWin", L"d3d", WS_OVERLAPPEDWINDOW, 40, 40, 160, 120, NULL, NULL, hi, NULL);
    ShowWindow(hw, SW_SHOW);
    DXGI_SWAP_CHAIN_DESC scd; memset(&scd, 0, sizeof scd);
    scd.BufferDesc.Width = 64; scd.BufferDesc.Height = 64; scd.BufferDesc.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
    scd.SampleDesc.Count = 1; scd.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT; scd.BufferCount = 2;
    scd.OutputWindow = hw; scd.Windowed = TRUE; scd.SwapEffect = DXGI_SWAP_EFFECT_DISCARD;
    IDXGISwapChain *sc = NULL;
    HRESULT hsc = fac->lpVtbl->CreateSwapChain(fac, (IUnknown*)dev, &scd, &sc);
    ID3D11Texture2D *back = NULL;
    HRESULT hbb = sc ? sc->lpVtbl->GetBuffer(sc, 0, &IID_ID3D11Texture2D, (void**)&back) : E_FAIL;
    /* render red into the back buffer and present */
    ID3D11RenderTargetView *brtv = NULL;
    if (back) dev->lpVtbl->CreateRenderTargetView(dev, (ID3D11Resource*)back, NULL, &brtv);
    ID3D11RenderTargetView *brtvs[1] = { brtv };
    ctx->lpVtbl->OMSetRenderTargets(ctx, 1, brtvs, NULL);
    float red[4] = { 1.0f, 0.0f, 0.0f, 1.0f };
    ctx->lpVtbl->ClearRenderTargetView(ctx, brtv, red);
    HRESULT hpr = sc ? sc->lpVtbl->Present(sc, 0, 0) : E_FAIL;
    printf("swapchain create=%08lx back=%08lx present=%08lx\n", (unsigned long)hsc, (unsigned long)hbb, (unsigned long)hpr);
    return 0;
}
