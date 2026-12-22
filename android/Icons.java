import java.awt.*;
import java.awt.image.BufferedImage;
import java.io.File;
import javax.imageio.ImageIO;

/** From the approved 512 px logo: java Icons.java logo-512.png res */
class Icons {
    public static void main(String[] args) throws Exception {
        BufferedImage logo = ImageIO.read(new File(args[0]));
        int n = logo.getWidth();
        // Only the drawing, without the lilac square: how dark a pixel is becomes how solid it is.
        BufferedImage drawing = new BufferedImage(n, n, BufferedImage.TYPE_INT_ARGB);
        int light = 0x9B, dark = 0x0B;
        for (int y = 0; y < n; y++) for (int x = 0; x < n; x++) {
            int pixel = logo.getRGB(x, y);
            double solid = (light - (pixel >> 8 & 255)) / (double) (light - dark);
            solid = Math.max(0, Math.min(1, (solid - 0.06) / 0.9));
            if (pixel >>> 24 < 250) solid = 0;
            drawing.setRGB(x, y, (int) Math.round(solid * 255) << 24 | 0x260B43);
        }
        // Adaptive layers are 108 dp and show the middle 72: the logo keeps its size, the lilac runs past every edge.
        save(place(drawing, 432, 288), args[1] + "/drawable-xxxhdpi/ic_mask.png");
        // Status bar: white, cropped to the drawing.
        BufferedImage small = place(drawing, 96, 104);
        for (int y = 0; y < 96; y++) for (int x = 0; x < 96; x++) small.setRGB(x, y, small.getRGB(x, y) | 0xFFFFFF);
        save(small, args[1] + "/drawable-xxxhdpi/ic_status.png");
        save(place(logo, 160, 160), args[1] + "/drawable-xxxhdpi/logo.png");
    }

    static BufferedImage place(BufferedImage image, int canvas, int size) {
        // Halving first keeps the thin lines clean.
        while (image.getWidth() / 2 >= size) image = scale(image, image.getWidth() / 2, image.getWidth() / 2);
        return scale(image, canvas, size);
    }

    static BufferedImage scale(BufferedImage image, int canvas, int size) {
        BufferedImage out = new BufferedImage(canvas, canvas, BufferedImage.TYPE_INT_ARGB);
        Graphics2D g = out.createGraphics();
        g.setRenderingHint(RenderingHints.KEY_INTERPOLATION, RenderingHints.VALUE_INTERPOLATION_BICUBIC);
        g.drawImage(image, (canvas - size) / 2, (canvas - size) / 2, size, size, null);
        g.dispose();
        return out;
    }

    static void save(BufferedImage image, String path) throws Exception {
        ImageIO.write(image, "png", new File(path));
    }
}
