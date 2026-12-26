// App 图标生成器:纯 CoreGraphics 绘制 1024×1024 图标(纸质笔记本线稿)。
// 产出 build/appicon-1024.png,再经 iconset/iconutil 合成 build/AppIcon.icns。
//
// 再生流程(icns 缺失或改稿时手动执行;scripts/bundle.sh 会在 icns 缺失时自动走同一路径):
//   xcrun swiftc -O -o build/make_icon scripts/make_icon.swift && ./build/make_icon
//   mkdir -p build/AppIcon.iconset
//   sips -z 16 16     build/appicon-1024.png --out build/AppIcon.iconset/icon_16x16.png
//   sips -z 32 32     build/appicon-1024.png --out build/AppIcon.iconset/icon_16x16@2x.png
//   sips -z 32 32     build/appicon-1024.png --out build/AppIcon.iconset/icon_32x32.png
//   sips -z 64 64     build/appicon-1024.png --out build/AppIcon.iconset/icon_32x32@2x.png
//   sips -z 128 128   build/appicon-1024.png --out build/AppIcon.iconset/icon_128x128.png
//   sips -z 256 256   build/appicon-1024.png --out build/AppIcon.iconset/icon_128x128@2x.png
//   sips -z 256 256   build/appicon-1024.png --out build/AppIcon.iconset/icon_256x256.png
//   sips -z 512 512   build/appicon-1024.png --out build/AppIcon.iconset/icon_256x256@2x.png
//   sips -z 512 512   build/appicon-1024.png --out build/AppIcon.iconset/icon_512x512.png
//   sips -z 1024 1024 build/appicon-1024.png --out build/AppIcon.iconset/icon_512x512@2x.png
//   iconutil -c icns build/AppIcon.iconset -o build/AppIcon.icns
import Foundation
import CoreGraphics
import AppKit

let S = 1024
let ctx = CGContext(data: nil, width: S, height: S, bitsPerComponent: 8, bytesPerRow: 0,
                    space: CGColorSpace(name: CGColorSpace.sRGB)!,
                    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
// 底板:纸白圆角方块(Apple squircle 近似,内缩 100,圆角 185)
ctx.setFillColor(CGColor(srgbRed: 0.969, green: 0.965, blue: 0.953, alpha: 1))
ctx.addPath(CGPath(roundedRect: CGRect(x: 100, y: 100, width: 824, height: 824), cornerWidth: 185, cornerHeight: 185, transform: nil))
ctx.fillPath()

// 32 空间 → 1024 空间:X(x)=151.9+23.6x  Y(y)=889.6-23.6y (y 翻转)
func X(_ x: CGFloat) -> CGFloat { 151.9 + 23.6 * x }
func Y(_ y: CGFloat) -> CGFloat { 889.6 - 23.6 * y }
let ink = CGColor(srgbRed: 15.0/255, green: 18.0/255, blue: 25.0/255, alpha: 1)
ctx.setStrokeColor(ink); ctx.setFillColor(ink)
ctx.setLineWidth(27); ctx.setLineCap(.round); ctx.setLineJoin(.round)

// 本子本体:圆角矩形描边 (8.5,4.5)-(23.5,27.5) r=2.5
let r: CGFloat = 2.5
let rect = CGRect(x: X(8.5), y: Y(27.5), width: 23.6*15, height: 23.6*23)
ctx.addPath(CGPath(roundedRect: rect, cornerWidth: 23.6*r, cornerHeight: 23.6*r, transform: nil))
ctx.strokePath()

// 装订圈 ×4:实心圆 r=1.15
for cy in [8.5, 13.0, 17.5, 22.0] {
    let cr = 23.6*1.15
    ctx.fillEllipse(in: CGRect(x: X(7.6)-cr, y: Y(CGFloat(cy))-cr, width: 2*cr, height: 2*cr))
}

// 字线 ×3
for (x0, x1, y) in [(11.5, 20.5, CGFloat(10.5)), (11.5, 20.5, 14.5), (11.5, 19.0, 17.5)] {
    ctx.move(to: CGPoint(x: X(CGFloat(x0)), y: Y(y)))
    ctx.addLine(to: CGPoint(x: X(CGFloat(x1)), y: Y(y)))
    ctx.strokePath()
}

let img = ctx.makeImage()!
let rep = NSBitmapImageRep(cgImage: img)
let png = rep.representation(using: .png, properties: [:])!

// 输出到仓库 build/(目录不存在则建)
let fm = FileManager.default
let cwd = fm.currentDirectoryPath
let buildDir = URL(fileURLWithPath: cwd).appendingPathComponent("build")
try fm.createDirectory(at: buildDir, withIntermediateDirectories: true)
try png.write(to: buildDir.appendingPathComponent("appicon-1024.png"))
print("build/appicon-1024.png done")
