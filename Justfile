# ClipStack 常用任务（nsh TSX 版）

# 默认：列出全部任务
default:
    just --list

# 开发模式（热更新）
run:
    nsh run

# 类型检查（TS + cargo check ext + 生成 .nsh/types）
check:
    nsh check

# headless 测试
test:
    nsh test

# 构建到 .nsh/out
build:
    nsh build

# 打包 macOS 产物（只能在 macOS 上跑；首次会从源码编译 release runner，较久）
package-macos:
    nsh package --target macos

# 打包 Windows 产物（有 cargo 时从源码编译 release runner，首次较久）
package-windows:
    nsh package --target windows

# 清理构建产物
clean:
    rm -rf .nsh/out
