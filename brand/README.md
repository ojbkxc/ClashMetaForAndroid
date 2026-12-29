# 蓝星网络正式品牌资源

`blueplanet-official.png` 是用户明确确认使用的原始 PNG，未重绘、压平、裁切或更改原始色彩/alpha。
原始 1254×1254 RGBA，1,384,393 B，SHA-256
`c0c02710183b85295179068f5cf6f899fa4de22b56caf410c8d466087dd330af`。
透明/半透明/完全不透明像素分别为 587439 / 984548 / 529。原图在此目录保留，不直接打包进 APK。

- `tools/brand/generate_brand_assets.py` 只做同一原图的等比 alpha-aware LANCZOS 尺寸变换、
  必要的透明 inset 和无损 PNG / WebP 编码；不移除原图极低 alpha 细节或另加底板。
  `asset-manifest.json` 精确登记每个生成文件尺寸、字节、SHA 和实际 alpha 统计。
- Android 旧版 launcher 是 48/72/96/144/192px 透明 PNG 且 normal/round 共用资源。
  API26+ adaptive foreground 是 432px/xxxhdpi（108dp），全图缩至 64dp，主体 alpha≥8
  落在 66dp 安全圆区；背景 XML 透明、无白黑底板。[Android adaptive icon 尺寸规范](https://developer.android.com/develop/ui/compose/system/icon_design_adaptive)。
  OEM 自行施加的 mask/壁纸/主题效果不是本资源控制的，真机待验证。
- 主页账户默认品牌仍使用现有账户按钮和24dp图标位置；关于页64dp使用同一256px无损 WebP。
  真实账户状态及点击行为不变。通知/VPN/快捷设置继续原系统单色标识。
  中央真实动态地球控件、NASA 地表和连接状态显示与品牌图案严格分离，均未修改。
- Web 图标/桌面侧边栏使用128px同源 PNG；web/playstore 512px 和 Leanback banner320×180 同样有 alpha。
  这些品牌资源不表示真实节点位置或实时流量，也不增加远程请求或权限。

验证：

```sh
python3 tools/brand/generate_brand_assets.py --check
BRAND_AAPT2=/path/to/sdk/aapt2 BRAND_ANDROID_JAR=/path/to/android.jar \
  python3 -m unittest discover -s tools -p test_official_brand_assets.py
```

真实 AAPT2 测试将 launcher/adaptive/home/about/banner 光栅样本编译进独立资源夹具 APK，
再执行资源路径缩短/名称折叠，逐张比对解码后的 alpha；这不是完整应用签名 APK 或真机 launcher 截图。
全量 Go/Rust APK 需从最终源码重新构建并验证，未改变版本、包名、签名或发布设置。
