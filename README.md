# mitis

![логотип mitis](assets/logo.jpg)

64-битное микроядро на Rust. Большая часть кода написана в safe, unsafe остался только там, где без него к железу не подобраться: точечные блоки в boot, console, paging и при загрузке дескрипторов. В коде нет комментариев, имена говорят сами за себя.

Проект растёт из набора свежих статей о ядрах: seL4, RedLeaf, Atmosphere, seL4 MCS, Aeolia, Interval VM, CortenMM и другие. Какая статья на что влияет, расписано в [ROADMAP.md](ROADMAP.md).

## Статус

Ядро загружается через Limine на BIOS и UEFI. После загрузки поднимается консоль во framebuffer, лог дублируется в serial (COM1), работают GDT, IDT, PIC, таймер PIT и клавиатура PS/2. Страницы живут в собственных таблицах ядра: на старте ядро копирует раскладку Limine, переключается на свой P4 и гоняет self-тест map/unmap. Доступна куча на 64 МиБ и мини-shell.

## Сборка и запуск

Нужен rustup (версию и таргет x86_64-unknown-none подтянет rust-toolchain.toml), для ISO - xorriso, для запуска - QEMU.

    cargo build --release
    make iso
    make run

Готовое ядро лежит в target/x86_64-unknown-none/release/mitis, загрузочный образ в dist/mitis.iso.

## Shell

После загрузки открывается приглашение mitis>. Команды: help, info, clear, uptime, halt.

## Устройство

- boot: запросы Limine (framebuffer, hhdm, memory map) и разбор ответов
- console: текстовая консоль поверх framebuffer, шрифт 8x8 с масштабом 2, скролл
- arch: GDT, IDT, PIC, PIT, клавиатура PS/2, serial
- memory: свой P4 и переключение CR3, map/unmap API, аллокатор фреймов с возвратом страниц, куча на 64 МиБ

CI на каждый пуш проверяет формат, clippy с -D warnings, release-сборку и загрузку ядра в QEMU с проверкой вывода в serial.
