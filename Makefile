LIMINE_VERSION := v9.x-binary
LIMINE_DIR := build/limine
KERNEL := target/x86_64-unknown-none/release/mitis
ISO := dist/mitis.iso

.PHONY: all iso run clean

all: iso

iso: $(ISO)

kernel:
        cargo build --release

$(LIMINE_DIR)/bin/limine-bios-cd.bin:
        git clone --depth 1 --branch $(LIMINE_VERSION) https://github.com/limine-bootloader/limine.git $(LIMINE_DIR)

$(ISO): kernel $(LIMINE_DIR)/bin/limine-bios-cd.bin
        mkdir -p build/iso/boot/kernels build/iso/boot/limine dist
        cp $(KERNEL) build/iso/boot/kernels/mitis
        cp limine.conf build/iso/boot/limine.conf
        cp $(LIMINE_DIR)/bin/limine-bios.sys $(LIMINE_DIR)/bin/limine-bios-cd.bin $(LIMINE_DIR)/bin/limine-uefi-cd.bin build/iso/boot/limine/
        xorriso -as mkisofs -b boot/limine/limine-bios-cd.bin -no-emul-boot -boot-load-size 4 -boot-info-table --efi-boot boot/limine/limine-uefi-cd.bin -efi-boot-part --efi-boot-image --protective-msdos-label build/iso -o $(ISO)
        $(LIMINE_DIR)/bin/limine bios-install $(ISO)

run: iso
        qemu-system-x86_64 -M q35 -m 512M -cdrom $(ISO) -serial stdio -display none

clean:
        rm -rf build dist
        cargo clean
