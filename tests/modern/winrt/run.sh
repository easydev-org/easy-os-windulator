#!/usr/bin/env bash
# P4.5 WinRT + MSIX gate: RoGetActivationFactory built-in runtime classes
# (Windows.Foundation.Uri + IUriRuntimeClassFactory CreateUri/CreateWithRelativeUri
# -> IUriRuntimeClass props/Equals/CombineUri, PropertyValue statics ->
# IPropertyValue, Collections.ValueSet via RoActivateInstance IMap ops,
# WwwFormUrlDecoder -> GetFirstValueByName with percent-decoding), unknown class
# -> REGDB_E_CLASSNOTREG; package identity: unpackaged -> APPMODEL_ERROR_NO_PACKAGE
# (15700), packaged (WINDULATOR_PACKAGE_FAMILY/FULL_NAME/PATH) -> length
# negotiation ERROR_INSUFFICIENT_BUFFER then ERROR_SUCCESS for
# GetCurrentPackageFullName/FamilyName/Id/AUMID/GetPackagePathByFullName/
# AppPolicyGetWindowingModel.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP modern_winrt (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/winrt_probe.c" -o "$OUT/winrt_probe.exe" -lole32 -luser32 2>/dev/null
WROOT="$(mktemp -d "$WTMP/windulator_modern_winrt.XXXXXX")"
ok=1
set +e
out="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/winrt_probe.exe" 2>/dev/null | tr -d '\r')"
rc=$?
set -e
echo "$out"
[ "$rc" -eq 0 ] || { echo "exit $rc"; ok=0; }
echo "$out" | grep -qx 'uri fac=00000000 create=00000000 abs=https://user:pw@www.contoso.com:8443/a/b/file.txt?x=1&y=2#frag' || { echo "Uri activation failed"; ok=0; }
echo "$out" | grep -qx 'uri parts scheme=https host=www.contoso.com port=8443 path=/a/b/file.txt query=?x=1&y=2 frag=#frag ext=.txt user=user dom=contoso.com susp=0' || { echo "Uri properties failed"; ok=0; }
echo "$out" | grep -qx 'uri rel=00000000 eq=0 combined=https://example.com/dir/z.txt' || { echo "Uri relative/Equals/CombineUri failed"; ok=0; }
echo "$out" | grep -qx 'pv fac=00000000 create=00000000/00000000/00000000 type=5 u32=12345 str=hello bool=1' || { echo "PropertyValue failed"; ok=0; }
echo "$out" | grep -qx 'valueset create=00000000 size=1 has=1 lookup=12345' || { echo "ValueSet IMap failed"; ok=0; }
echo "$out" | grep -qx 'decoder fac=00000000 iids=1 size=2 entries=b=two x,a=three b=two x' || { echo "WwwFormUrlDecoder failed"; ok=0; }
echo "$out" | grep -qx 'unknown hr=80040154 ptr=0' || { echo "unknown class should be REGDB_E_CLASSNOTREG"; ok=0; }
echo "$out" | grep -qx 'pkg unpackaged full=15700 len=0' || { echo "unpackaged identity failed"; ok=0; }
echo "$out" | grep -qx 'pkg full=15700 len=256 () fam=15700 () aumid=15703 () id=15700 wm=0' || { echo "unpackaged API failed"; ok=0; }
echo "$out" | grep -qx 'pkg idlen=128 path=234 ()' || { echo "unpackaged path failed"; ok=0; }
# packaged process identity
set +e
out2="$(WINDULATOR_PACKAGE_FAMILY=Windulator.Demo_8wekyb3d8bbwe \
  WINDULATOR_PACKAGE_FULL_NAME=Windulator.Demo_1.2.3.4_x64__8wekyb3d8bbwe \
  WINDULATOR_PACKAGE_PATH='C:\Program Files\WindowsApps\Windulator.Demo_1.2.3.4_x64__8wekyb3d8bbwe' \
  WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/winrt_probe.exe" 2>/dev/null | tr -d '\r')"
rc=$?
set -e
echo "$out2" | tail -4
[ "$rc" -eq 0 ] || { echo "packaged exit $rc"; ok=0; }
echo "$out2" | grep -qx 'pkg unpackaged full=122 len=43' || { echo "packaged length negotiation failed"; ok=0; }
echo "$out2" | grep -qx 'pkg full=0 len=43 (Windulator.Demo_1.2.3.4_x64__8wekyb3d8bbwe) fam=0 (Windulator.Demo_8wekyb3d8bbwe) aumid=0 (Windulator.Demo!App) id=0 wm=1' || { echo "packaged identity APIs failed"; ok=0; }
echo "$out2" | grep -Fqx 'pkg idlen=56 path=0 (C:\Program Files\WindowsApps\Windulator.Demo_1.2.3.4_x64__8wekyb3d8bbwe)' || { echo "package path/package id failed"; ok=0; }
# P5.3: Storage (folder/file + async + FileIO) and Package.Current
mkdir -p "$WROOT/C:/work"; printf seed > "$WROOT/C:/work/winrt_io.txt"
"$CC" -O1 "$HERE/winrt2_probe.c" -o "$OUT/winrt2_probe.exe" -lole32 -luser32 2>/dev/null
out3="$(WINDULATOR_PACKAGE_FAMILY=Windulator.Demo_8wekyb3d8bbwe WINDULATOR_PACKAGE_FULL_NAME=Windulator.Demo_1.2.3.4_x64__8wekyb3d8bbwe WINDULATOR_PACKAGE_PATH='C:\Program Files\WindowsApps\Windulator.Demo_1.2.3.4_x64__8wekyb3d8bbwe' WINDULATOR_ROOT="$WROOT" timeout 20 "$RT" "$OUT/winrt2_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$out3"
echo "$out3" | grep -qx 'storage folder fac=1 async=00000000 status=1 cb=1 results=00000000 name=' || { echo "WinRT StorageFolder/async failed"; ok=0; }
echo "$out3" | grep -qx 'storage file fac=1 async=00000000 name=winrt_io.txt type=.txt write=00000000 append=00000000 read=00000000 text=hello winrt!' || { echo "WinRT StorageFile/FileIO failed"; ok=0; }
echo "$out3" | grep -qx 'package fac=1 hr=00000000 name=Windulator.Demo ver=1.2.3.4 arch=9 pubid=8wekyb3d8bbwe full=Windulator.Demo_1.2.3.4_x64__8wekyb3d8bbwe' || { echo "WinRT Package.Current failed"; ok=0; }
# P5.3 MSIX DLL activation: a CLSID registered only in the package
# AppxManifest.xml (InProcessServer Path + ActivatableClassId) is activated
# through CoCreateInstance -> DllGetClassObject -> IClassFactory::CreateInstance.
"$CC" -O1 "$HERE/appx_com_probe.c" -o "$OUT/appx_com_probe.exe" -lole32 2>/dev/null
mkdir -p "$WROOT/C:/pkg"; cp "$HERE/pkg/AppxManifest.xml" "$WROOT/C:/pkg/"; cp "$OUT/regdemo.dll" "$WROOT/C:/pkg/" 2>/dev/null || cp "$HERE/../ipc/out/regdemo.dll" "$WROOT/C:/pkg/" 2>/dev/null || true
if [ -f "$WROOT/C:/pkg/regdemo.dll" ]; then
  aout="$(WINDULATOR_PACKAGE_PATH='C:\pkg' WINDULATOR_PACKAGE_FAMILY=Windulator.Demo_8wekyb3d8bbwe WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/appx_com_probe.exe" 2>/dev/null | tr -d '\r')"
  echo "$aout"
  echo "$aout" | grep -qx 'appx com hr=00000000 value=4660' || { echo "MSIX DLL activation failed"; ok=0; }
else echo "SKIP MSIX DLL activation (regdemo.dll not built)"; fi
# P5.7 AppContainer: token AppContainer state (unpackaged vs packaged),
# CreateRestrictedToken, CreateAppContainerProfile, DeriveAppContainerSid.
"$CC" -O1 "$HERE/appcontainer_probe.c" -o "$OUT/appcontainer_probe.exe" -ladvapi32 2>/dev/null
acout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/appcontainer_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$acout"
echo "$acout" | grep -qx 'advapi proc=1/1/1/1' || { echo "AppContainer procs missing"; ok=0; }
echo "$acout" | grep -qx 'open-token ok=1' || { echo "OpenProcessToken failed"; ok=0; }
echo "$acout" | grep -qx 'is-appcontainer ok=1 val=0' || { echo "unpackaged TokenIsAppContainer wrong"; ok=0; }
echo "$acout" | grep -qx 'capabilities ok=1 len=8' || { echo "TokenCapabilities failed"; ok=0; }
echo "$acout" | grep -qx 'create-restricted-token ok=1 tok=1' || { echo "CreateRestrictedToken failed"; ok=0; }
echo "$acout" | grep -qx 'create-profile hr=00000000 sid=1' || { echo "CreateAppContainerProfile failed"; ok=0; }
echo "$acout" | grep -qx 'derive-sid hr=00000000 sid=1' || { echo "DeriveAppContainerSid failed"; ok=0; }
acp="$(WINDULATOR_PACKAGE_FAMILY=Windulator.Demo_8wekyb3d8bbwe WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/appcontainer_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$acp" | grep -q 'is-appcontainer ok=1 val=1' || { echo "packaged TokenIsAppContainer wrong"; ok=0; }
echo "$acp" | grep -q 'appcontainer-sid ok=1 valid=1 len=16' || { echo "packaged TokenAppContainerSid wrong"; ok=0; }
# P5.8 WinUI 3 minimal runtime classes (Microsoft.UI.Xaml.Application/Window,
# DispatcherQueue, DispatcherQueueController, TextBlock).
"$CC" -O1 "$HERE/winui3_probe.c" -o "$OUT/winui3_probe.exe" -lole32 2>/dev/null
wout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/winui3_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$wout"
echo "$wout" | grep -qx 'app fac=1 start=1 cb=1' || { echo "WinUI3 Application.Start failed"; ok=0; }
echo "$wout" | grep -qx 'dispatcher statics=1 dq=1 enqueue=1 ran=1' || { echo "WinUI3 DispatcherQueue failed"; ok=0; }
echo "$wout" | grep -qx 'controller fac=1 ok=1' || { echo "WinUI3 DispatcherQueueController failed"; ok=0; }
echo "$wout" | grep -qx 'window title=WinUI 3 Hello hr=00000000 textblock=1' || { echo "WinUI3 Window/TextBlock failed"; ok=0; }
echo "$wout" | grep -qx 'window activated=1 closed=1' || { echo "WinUI3 Window Activate/Close failed"; ok=0; }
echo "$wout" | grep -qx 'winui3-probe-done' || { echo "WinUI3 probe did not finish"; ok=0; }
# P7.1 WebView2 bootstrap: when WebView2Loader.dll is present, probe
# CreateCoreWebView2EnvironmentWithOptions; no Edge WebView2 runtime is
# installed in this pod, so the probe must fail cleanly (no crash) and is
# reported as an explicit GAP (never silent).
"$CC" -O1 "$HERE/webview2_probe.c" -o "$OUT/webview2_probe.exe" 2>/dev/null
# Real WebView2Loader.dll from nuget Microsoft.Web.WebView2 1.0.4443.33 (x64),
# staged beside the probe so LoadLibraryA("WebView2Loader.dll") resolves the
# genuine PE loader.  The Edge WebView2 runtime itself is not registered in
# this pod, so version query / CreateCoreWebView2EnvironmentWithOptions must
# fail cleanly (HRESULT 0x80070002) and be reported as an explicit GAP.
if [ -f "$HERE/assets/WebView2Loader.dll" ]; then cp "$HERE/assets/WebView2Loader.dll" "$OUT/WebView2Loader.dll"; fi
wvout="$(cd "$OUT" && WINDULATOR_ROOT="$WROOT" timeout 20 "$RT" "$OUT/webview2_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$wvout"
echo "$wvout" | grep -q 'webview2-probe-done' || { echo "WebView2 probe crashed"; ok=0; }
if echo "$wvout" | grep -q 'gap=no-loader'; then
  echo "WebView2: GAP no WebView2Loader.dll"
elif echo "$wvout" | grep -q 'create=1 ver=1'; then
  echo "$wvout" | grep -q 'version-hr=80070002' || { echo "WebView2 version query unexpected"; ok=0; }
  echo "$wvout" | grep -q 'create-env hr=80070002' || { echo "WebView2 env creation unexpected"; ok=0; }
  echo "WebView2: loader real (nuget 1.0.4443.33), GAP no Edge WebView2 runtime registered"
else
  echo "WebView2: GAP loader present without expected entry points"
fi
# P5.9 XAML markup + layout: XamlReader.Load -> StackPanel/TextBlock/Border,
# Measure/Arrange, DesiredSize/ActualWidth/Children checks.
"$CC" -O1 "$HERE/xaml_layout_probe.c" -o "$OUT/xaml_layout_probe.exe" -lole32 2>/dev/null
xout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_layout_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$xout"
echo "$xout" | grep -qx 'xamlreader hr=00000000 ok=1' || { echo "XamlReader activation failed"; ok=0; }
echo "$xout" | grep -qx 'load hr=00000000 ok=1' || { echo "XamlReader.Load failed"; ok=0; }
echo "$xout" | grep -qx 'stack children=3 desired=120x72' || { echo "XAML layout desired size wrong"; ok=0; }
echo "$xout" | grep -qx 'child0 at 10,20 child1 at 10,44' || { echo "XAML StackPanel arrange wrong"; ok=0; }
echo "$xout" | grep -qx 'child0 desired=120x24 text=Hello border-kids=1' || { echo "XAML TextBlock/Border wrong"; ok=0; }
echo "$xout" | grep -qx 'xaml-layout-done ok=1' || { echo "XAML layout probe did not finish"; ok=0; }
# P5.10 XAML styles + x:Name: Style TargetType / keyed StaticResource / FindName
"$CC" -O1 "$HERE/xaml_style_probe.c" -o "$OUT/xaml_style_probe.exe" -lole32 2>/dev/null
sout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_style_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$sout"
echo "$sout" | grep -qx 'children=2 a=1 b=1 desired_a=100x20 desired_b=100x20 text_b=Styled' || { echo "XAML style/FindName wrong"; ok=0; }
echo "$sout" | grep -qx 'xaml-style-done ok=1' || { echo "XAML style probe did not finish"; ok=0; }
# P5.11 XAML {Binding}: DataContext/BindingContext inheritance
"$CC" -O1 "$HERE/xaml_binding_probe.c" -o "$OUT/xaml_binding_probe.exe" -lole32 2>/dev/null
bout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_binding_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$bout"
echo "$bout" | grep -qx 'children=3 t0=Alice t1=Admin nested=Bob' || { echo "XAML binding resolution wrong"; ok=0; }
echo "$bout" | grep -qx 'xaml-binding-done ok=1' || { echo "XAML binding probe did not finish"; ok=0; }
# P5.22 XAML TwoWay binding: TextBox {Binding Name, Mode=TwoWay} -> put_Text
# pushes the value back into DataContext and re-resolves the sibling TextBlock.
"$CC" -O1 "$HERE/xaml_twoway_probe.c" -o "$OUT/xaml_twoway_probe.exe" -lole32 2>/dev/null
twout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_twoway_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$twout"
echo "$twout" | grep -qx 'children=2 init textbox=Alice textblock=Alice' || { echo "XAML TwoWay initial resolution wrong"; ok=0; }
echo "$twout" | grep -qx 'after textbox=Bob textblock=Bob' || { echo "XAML TwoWay update failed"; ok=0; }
echo "$twout" | grep -qx 'xaml-twoway-done ok=1' || { echo "XAML TwoWay probe did not finish"; ok=0; }
# P5.23 XAML ItemsControl / ListBox: items are child elements, 24px rows,
# Measure/Arrange + RenderTree.
"$CC" -O1 "$HERE/xaml_items_probe.c" -o "$OUT/xaml_items_probe.exe" -lole32 2>/dev/null
itout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_items_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$itout"
echo "$itout" | grep -qx 'children=3 desired=43x72' || { echo "XAML ItemsControl layout wrong"; ok=0; }
echo "$itout" | grep -qx 'item1 text=Beta at=4,24 desired=28x16' || { echo "XAML ItemsControl item placement wrong"; ok=0; }
echo "$itout" | grep -qx 'render hr=00000000' || { echo "XAML ItemsControl render failed"; ok=0; }
echo "$itout" | grep -qx 'xaml-items-done ok=1' || { echo "XAML ItemsControl probe did not finish"; ok=0; }
# P5.24 XAML ItemsControl + DataTemplate (inline ItemTemplate="<Border><TextBlock
# Text="{Binding Name}"/></Border>"): each item's text becomes the data for the
# instantiated template.
"$CC" -O1 "$HERE/xaml_datatemplate_probe.c" -o "$OUT/xaml_datatemplate_probe.exe" -lole32 2>/dev/null
dtout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_datatemplate_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$dtout"
echo "$dtout" | grep -qx 'children=2 item0=Alpha item1=Beta border_kids=1' || { echo "XAML DataTemplate instantiation wrong"; ok=0; }
echo "$dtout" | grep -qx 'desired=59x64' || { echo "XAML DataTemplate layout wrong"; ok=0; }
echo "$dtout" | grep -qx 'xaml-datatemplate-done ok=1' || { echo "XAML DataTemplate probe did not finish"; ok=0; }
# P5.25 XAML Border Padding/Margin/CornerRadius + Background hex.
"$CC" -O1 "$HERE/xaml_border_probe.c" -o "$OUT/xaml_border_probe.exe" -lole32 2>/dev/null
bdout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_border_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$bdout"
echo "$bdout" | grep -qx 'desired=28x18 child_at=4,4' || { echo "XAML Border padding/layout wrong"; ok=0; }
echo "$bdout" | grep -qx 'render hr=00000000' || { echo "XAML Border render failed"; ok=0; }
echo "$bdout" | grep -qx 'xaml-border-done ok=1' || { echo "XAML Border probe did not finish"; ok=0; }
# P5.26 XAML state: Foreground hex, IsEnabled, ListBox SelectedIndex.
"$CC" -O1 "$HERE/xaml_state_probe.c" -o "$OUT/xaml_state_probe.exe" -lole32 2>/dev/null
stout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_state_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$stout"
echo "$stout" | grep -qx 'btn_enabled=0 lb_selected=1' || { echo "XAML state attributes wrong"; ok=0; }
echo "$stout" | grep -qx 'after btn_enabled=1 lb_selected=0' || { echo "XAML state setters wrong"; ok=0; }
echo "$stout" | grep -qx 'xaml-state-done ok=1' || { echo "XAML state probe did not finish"; ok=0; }
# P5.27 XAML ProgressBar: Value attribute + put_Value, layout 120x8.
"$CC" -O1 "$HERE/xaml_progress_probe.c" -o "$OUT/xaml_progress_probe.exe" -lole32 2>/dev/null
prout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_progress_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$prout"
echo "$prout" | grep -qx 'desired=120x8 value=0.50' || { echo "XAML ProgressBar layout/value wrong"; ok=0; }
echo "$prout" | grep -qx 'after value=0.75' || { echo "XAML ProgressBar put_Value wrong"; ok=0; }
echo "$prout" | grep -qx 'xaml-progress-done ok=1' || { echo "XAML ProgressBar probe did not finish"; ok=0; }
# P5.28 XAML TextBox PlaceholderText / AcceptsReturn multiline / RadioButton.
"$CC" -O1 "$HERE/xaml_inputs2_probe.c" -o "$OUT/xaml_inputs2_probe.exe" -lole32 2>/dev/null
i2out="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_inputs2_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$i2out"
echo "$i2out" | grep -qx 'children=3 tb0=80x24 radio_checked=1' || { echo "XAML TextBox/RadioButton layout wrong"; ok=0; }
echo "$i2out" | grep -qx 'xaml-inputs2-done ok=1' || { echo "XAML inputs2 probe did not finish"; ok=0; }
# P5.29 XAML RelativePanel attached constraints (Below / RightOf / Align*CenterWith).
"$CC" -O1 "$HERE/xaml_relative_probe.c" -o "$OUT/xaml_relative_probe.exe" -lole32 2>/dev/null
rlout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_relative_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$rlout"
echo "$rlout" | grep -qx 'children=3 hdr=10,20 body=10,40 badge=70,20' || { echo "XAML RelativePanel layout wrong"; ok=0; }
echo "$rlout" | grep -qx 'xaml-relative-done ok=1' || { echo "XAML RelativePanel probe did not finish"; ok=0; }
# P5.30 XAML Flyout/MenuFlyout (IsOpen, 8px padding, 24px rows, slots 36/37).
"$CC" -O1 "$HERE/xaml_flyout_probe.c" -o "$OUT/xaml_flyout_probe.exe" -lole32 2>/dev/null
flout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_flyout_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$flout"
echo "$flout" | grep -qx 'children=2 desired=65x64 item0=28,38 open=1' || { echo "XAML Flyout layout/open wrong"; ok=0; }
echo "$flout" | grep -qx 'after open=0' || { echo "XAML Flyout put_IsOpen wrong"; ok=0; }
echo "$flout" | grep -qx 'xaml-flyout-done ok=1' || { echo "XAML Flyout probe did not finish"; ok=0; }
# P5.31 XAML RatingControl (5 stars, Value 0..5, slots 34/35).
"$CC" -O1 "$HERE/xaml_rating_probe.c" -o "$OUT/xaml_rating_probe.exe" -lole32 2>/dev/null
raout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_rating_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$raout"
echo "$raout" | grep -qx 'desired=100x20 value=3' || { echo "XAML RatingControl layout/value wrong"; ok=0; }
echo "$raout" | grep -qx 'after value=4' || { echo "XAML RatingControl put_Value wrong"; ok=0; }
echo "$raout" | grep -qx 'xaml-rating-done ok=1' || { echo "XAML RatingControl probe did not finish"; ok=0; }
# P5.32 XAML CalendarView (SelectedDate YYYY-MM-DD, 224x220, slots 38/39).
"$CC" -O1 "$HERE/xaml_calendar_probe.c" -o "$OUT/xaml_calendar_probe.exe" -lole32 2>/dev/null
calout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_calendar_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$calout"
echo "$calout" | grep -qx 'desired=224x220 date=20261231' || { echo "XAML CalendarView layout/date wrong"; ok=0; }
echo "$calout" | grep -qx 'after date=20270115' || { echo "XAML CalendarView put_SelectedDate wrong"; ok=0; }
echo "$calout" | grep -qx 'xaml-calendar-done ok=1' || { echo "XAML CalendarView probe did not finish"; ok=0; }
# P5.33 XAML Expander (Header, IsExpanded, 32px header row, slots 40/41).
"$CC" -O1 "$HERE/xaml_expander_probe.c" -o "$OUT/xaml_expander_probe.exe" -lole32 2>/dev/null
exout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_expander_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$exout"
echo "$exout" | grep -qx 'e0=81x32 exp=0 e1=108x56 exp=1' || { echo "XAML Expander layout/state wrong"; ok=0; }
echo "$exout" | grep -qx 'after exp=1' || { echo "XAML Expander put_IsExpanded wrong"; ok=0; }
echo "$exout" | grep -qx 'xaml-expander-done ok=1' || { echo "XAML Expander probe did not finish"; ok=0; }
# P5.12 XAML Grid/Button controls (Content, padding, x:Name, layout)
"$CC" -O1 "$HERE/xaml_controls_probe.c" -o "$OUT/xaml_controls_probe.exe" -lole32 2>/dev/null
cout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_controls_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$cout"
echo "$cout" | grep -qx 'grid children=2 desired=200x54 btn desired=30x24 btn at 5,36 byname=1' || { echo "XAML Grid/Button layout wrong"; ok=0; }
echo "$cout" | grep -qx 'xaml-controls-done ok=1' || { echo "XAML controls probe did not finish"; ok=0; }
# P5.13 XAML Grid definitions + attached props + horizontal StackPanel
"$CC" -O1 "$HERE/xaml_grid_probe.c" -o "$OUT/xaml_grid_probe.exe" -lole32 2>/dev/null
gout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_grid_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$gout"
echo "$gout" | grep -qx 'grid desired=300x48 at 10,20 cells=(10,20)(110,20)(10,50) hstack=50x12 at 10,68' || { echo "XAML Grid definitions/horizontal StackPanel wrong"; ok=0; }
echo "$gout" | grep -qx 'xaml-grid-done ok=1' || { echo "XAML grid probe did not finish"; ok=0; }
# P5.14 XAML CheckBox/ToggleSwitch IsChecked + Toggle
"$CC" -O1 "$HERE/xaml_toggle_probe.c" -o "$OUT/xaml_toggle_probe.exe" -lole32 2>/dev/null
tout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_toggle_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$tout"
echo "$tout" | grep -qx 'children=3 init=1/0/0 after=0/1/1 c1_desired=58x24' || { echo "XAML toggle state/size wrong"; ok=0; }
echo "$tout" | grep -qx 'xaml-toggle-done ok=1' || { echo "XAML toggle probe did not finish"; ok=0; }
# P5.15 XAML ControlTemplate (Template= with TemplateBinding)
"$CC" -O1 "$HERE/xaml_template_probe.c" -o "$OUT/xaml_template_probe.exe" -lole32 2>/dev/null
tmout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_template_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$tmout"
echo "$tmout" | grep -qx 'button children=1 tmpl=1 tb=1 text=Save' || { echo "XAML ControlTemplate wrong"; ok=0; }
echo "$tmout" | grep -qx 'xaml-template-done ok=1' || { echo "XAML template probe did not finish"; ok=0; }
# P5.16 XAML Composition island: Window get_Island -> DComp device/root visual
"$CC" -O1 "$HERE/xaml_island_probe.c" -o "$OUT/xaml_island_probe.exe" -lole32 -luser32 2>/dev/null
iout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_island_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$iout"
echo "$iout" | grep -qx 'island hr=00000000 ok=1 same=1' || { echo "XAML island association failed"; ok=0; }
echo "$iout" | grep -qx 'device=1 (hr=00000000) root=1 (hr=00000000)' || { echo "XAML island device/root visual failed"; ok=0; }
echo "$iout" | grep -qx 'target=1 set-root=00000000 commit=00000000' || { echo "XAML island target/root/commit failed"; ok=0; }
echo "$iout" | grep -qx 'xaml-island-done ok=1' || { echo "XAML island probe did not finish"; ok=0; }
# P5.17 island end-to-end: D2D bitmap -> island root visual -> DComp commit -> window DC
"$CC" -O1 "$HERE/xaml_island_present_probe.c" -o "$OUT/xaml_island_present_probe.exe" -lole32 -luser32 -lgdi32 2>/dev/null
ipout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_island_present_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$ipout"
echo "$ipout" | grep -qx 'island present hr=00000000 target=1 set-root=00000000 commit=00000000' || { echo "island present setup failed"; ok=0; }
echo "$ipout" | grep -qx 'client=200x160 pixel in=0000ff out=ffffff' || { echo "island composed pixels wrong"; ok=0; }
echo "$ipout" | grep -qx 'island-present-done ok=1' || { echo "island present probe did not finish"; ok=0; }
# P5.18 XAML visual renderer -> D2D bitmap
"$CC" -O1 "$HERE/xaml_render_probe.c" -o "$OUT/xaml_render_probe.exe" -lole32 2>/dev/null
rout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_render_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$rout"
echo "$rout" | grep -qx 'render hr=00000000 ok=1' || { echo "XAML render class activation failed"; ok=0; }
echo "$rout" | grep -qx 'bg=ffffff btn=e0e0e0 txt=808080' || { echo "XAML render pixels wrong"; ok=0; }
echo "$rout" | grep -qx 'xaml-render-done ok=1' || { echo "XAML render probe did not finish"; ok=0; }
# P5.19 XAML -> D2D render -> Composition island -> window DC (end to end)
"$CC" -O1 "$HERE/xaml_window_render_probe.c" -o "$OUT/xaml_window_render_probe.exe" -lole32 -luser32 -lgdi32 2>/dev/null
wrout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_window_render_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$wrout"
echo "$wrout" | grep -qx 'render-window hr=00000000' || { echo "XAML RenderWindow failed"; ok=0; }
echo "$wrout" | grep -qx 'client=220x160 btn=e0e0e0 bg=ffffff' || { echo "XAML window render pixels wrong"; ok=0; }
echo "$wrout" | grep -qx 'xaml-window-render-done ok=1' || { echo "XAML window render probe did not finish"; ok=0; }
# P5.20 XAML TextBox/Slider layout + render
"$CC" -O1 "$HERE/xaml_inputs_probe.c" -o "$OUT/xaml_inputs_probe.exe" -lole32 2>/dev/null
inout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_inputs_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$inout"
echo "$inout" | grep -qx 'children=2 desired=120x44 tb=120x24 slider=120x20' || { echo "XAML TextBox/Slider layout wrong"; ok=0; }
echo "$inout" | grep -qx 'tb_in=ffffff tb_bd=808080 sl_track=c0c0c0 sl_thumb=0078d7' || { echo "XAML TextBox/Slider pixels wrong"; ok=0; }
echo "$inout" | grep -qx 'xaml-inputs-done ok=1' || { echo "XAML inputs probe did not finish"; ok=0; }
# P5.21 XAML ThemeResource + ResourceDictionary
"$CC" -O1 "$HERE/xaml_theme_probe.c" -o "$OUT/xaml_theme_probe.exe" -lole32 2>/dev/null
thout="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/xaml_theme_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$thout"
echo "$thout" | grep -qx 'res hr=00000000 ok=1' || { echo "ResourceDictionary activation failed"; ok=0; }
echo "$thout" | grep -qx 'accent=0078d7 bg=ffffff btn=336699' || { echo "ThemeResource fill wrong"; ok=0; }
echo "$thout" | grep -qx 'xaml-theme-done ok=1' || { echo "XAML theme probe did not finish"; ok=0; }
rm -rf "$WROOT"
if [ "$ok" -eq 1 ]; then echo "P4_MODERN_WINRT_PASS"; else echo "P4_MODERN_WINRT_FAIL"; exit 1; fi
