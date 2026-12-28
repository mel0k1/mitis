LIMINE_VERSION := v9.x-binary
LIMINE_DIR := build/limine
KERNEL := target/x86_64-unknown-none/release/mitis
ISO := dist/mitis.iso
USERSPACE_BINS := init ps2 ata nvme blktest rebel

.PHONY: all iso run clean userspace kernel

all: iso

iso: $(ISO)

userspace:
	set -e; for bin in $(USERSPACE_BINS); do RUSTFLAGS="-C relocation-model=static -C link-arg=-no-pie -C link-arg=-Tuserspace/link/$$bin.ld" cargo build -p userspace --release --bin $$bin; done
	touch kernel/src/user.rs

kernel: userspace
	cargo build --release

$(LIMINE_DIR)/Makefile:
	git clone --depth 1 --branch $(LIMINE_VERSION) https://github.com/limine-bootloader/limine.git $(LIMINE_DIR)

$(LIMINE_DIR)/limine: $(LIMINE_DIR)/Makefile
	make -C $(LIMINE_DIR)

$(ISO): kernel $(LIMINE_DIR)/limine
	mkdir -p build/iso/boot/kernels build/iso/boot/limine build/iso/EFI/BOOT dist
	cp $(KERNEL) build/iso/boot/kernels/mitis
	cp limine.conf build/iso/boot/limine/limine.conf
	cp $(LIMINE_DIR)/limine-bios.sys $(LIMINE_DIR)/limine-bios-cd.bin $(LIMINE_DIR)/limine-uefi-cd.bin build/iso/boot/limine/
	cp $(LIMINE_DIR)/BOOTX64.EFI $(LIMINE_DIR)/BOOTIA32.EFI build/iso/EFI/BOOT/
	xorriso -as mkisofs -R -r -J -b boot/limine/limine-bios-cd.bin -no-emul-boot -boot-load-size 4 -boot-info-table --efi-boot boot/limine/limine-uefi-cd.bin -efi-boot-part --efi-boot-image --protective-msdos-label build/iso -o $(ISO)
	$(LIMINE_DIR)/limine bios-install $(ISO)

run: iso
	qemu-system-x86_64 -M q35 -m 512M -cdrom $(ISO) -serial stdio -display none

clean:
	rm -rf build dist
	cargo clean
